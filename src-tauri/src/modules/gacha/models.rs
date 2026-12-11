use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const NONE_CHOICE: &str = "";
pub const RANDOM_CHOICE: &str = "__random__";
pub const OUTFITS_CHOICE: &str = "outfits";
pub const TOPS_BOTTOMS_CHOICE: &str = "tops_bottoms";
pub const LOCATIONS_CHOICE: &str = "locations";
pub const BACKGROUNDS_CHOICE: &str = "backgrounds";
pub const POSTURE_CHOICE: &str = "posture";
pub const GESTURES_CHOICE: &str = "gestures";
pub const EARS_RARE_CHOICE: &str = "rare";
pub const EARS_ALWAYS_CHOICE: &str = "always";

fn default_true() -> bool {
    true
}
fn default_repeat() -> i32 {
    1
}
fn default_prefix() -> String {
    "1girl, solo".into()
}
fn default_random() -> String {
    RANDOM_CHOICE.into()
}
fn default_ears() -> String {
    EARS_RARE_CHOICE.into()
}
fn default_scene() -> String {
    LOCATIONS_CHOICE.into()
}
fn default_preset_id() -> String {
    Uuid::new_v4().simple().to_string()
}
fn default_preset_name() -> String {
    "新预设".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaOptions {
    #[serde(default = "default_repeat")]
    pub repeat: i32,
    #[serde(default = "default_true")]
    pub replace_underscore_with_space: bool,
    #[serde(default)]
    pub include_nsfw: bool,
    #[serde(default)]
    pub allow_multi_person: bool,
    #[serde(default = "default_prefix")]
    pub prefix_tags: String,
    #[serde(default)]
    pub suffix_tags: String,

    #[serde(default)]
    pub artist: bool,
    #[serde(default)]
    pub character: bool,

    #[serde(default = "default_true")]
    pub hair_color: bool,
    #[serde(default = "default_random")]
    pub selected_hair_length: String,
    #[serde(default = "default_true")]
    pub hair_styles: bool,
    #[serde(default = "default_true")]
    pub eyes: bool,
    #[serde(default = "default_true")]
    pub face_and_expression: bool,
    #[serde(default = "default_ears")]
    pub ears_mode: String,
    #[serde(default)]
    pub selected_breasts_size: String,
    #[serde(default)]
    pub body_details: bool,

    #[serde(default = "default_random")]
    pub attire_mode: String,
    #[serde(default = "default_true")]
    pub legwear: bool,
    #[serde(default = "default_true")]
    pub footwear: bool,
    #[serde(default)]
    pub no_shoes: bool,
    #[serde(default)]
    pub accessories: bool,

    #[serde(default = "default_random")]
    pub action_mode: String,
    #[serde(default = "default_scene")]
    pub scene_mode: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presets: Option<Vec<GachaPreset>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_preset_id: Option<String>,
}

impl Default for GachaOptions {
    fn default() -> Self {
        Self {
            repeat: 1,
            replace_underscore_with_space: true,
            include_nsfw: false,
            allow_multi_person: false,
            prefix_tags: "1girl, solo".into(),
            suffix_tags: String::new(),
            artist: false,
            character: false,
            hair_color: true,
            selected_hair_length: RANDOM_CHOICE.into(),
            hair_styles: true,
            eyes: true,
            face_and_expression: true,
            ears_mode: EARS_RARE_CHOICE.into(),
            selected_breasts_size: NONE_CHOICE.into(),
            body_details: false,
            attire_mode: RANDOM_CHOICE.into(),
            legwear: true,
            footwear: true,
            no_shoes: false,
            accessories: false,
            action_mode: RANDOM_CHOICE.into(),
            scene_mode: LOCATIONS_CHOICE.into(),
            presets: None,
            selected_preset_id: None,
        }
    }
}

impl GachaOptions {
    pub fn core_only(&self) -> Self {
        let mut copy = self.clone();
        copy.presets = None;
        copy.selected_preset_id = None;
        copy
    }

    pub fn ensure_presets(&mut self) {
        if self.presets.is_none() {
            let defaults = default_presets();
            if self.selected_preset_id.is_none() {
                self.selected_preset_id = defaults.first().map(|p| p.id.clone());
            }
            self.presets = Some(defaults);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaPreset {
    #[serde(default = "default_preset_id")]
    pub id: String,
    #[serde(default = "default_preset_name")]
    pub name: String,
    #[serde(default)]
    pub options: GachaOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComboOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaComboCatalog {
    pub hair_lengths: Vec<ComboOption>,
    pub breasts_sizes: Vec<ComboOption>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaDrawItem {
    pub tags: Vec<String>,
    pub log_lines: Vec<String>,
    pub prompt_text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaRunOutcome {
    pub ok: bool,
    pub failure: Option<String>,
    pub items: Vec<GachaDrawItem>,
    pub all_text: String,
    pub all_report: String,
}

fn empty_core() -> GachaOptions {
    GachaOptions {
        hair_color: false,
        selected_hair_length: NONE_CHOICE.into(),
        hair_styles: false,
        eyes: false,
        face_and_expression: false,
        ears_mode: NONE_CHOICE.into(),
        selected_breasts_size: NONE_CHOICE.into(),
        body_details: false,
        attire_mode: NONE_CHOICE.into(),
        accessories: false,
        legwear: false,
        footwear: false,
        no_shoes: false,
        action_mode: NONE_CHOICE.into(),
        scene_mode: NONE_CHOICE.into(),
        ..GachaOptions::default()
    }
}

pub fn default_presets() -> Vec<GachaPreset> {
    let mut p1 = empty_core();
    p1.selected_hair_length = RANDOM_CHOICE.into();
    p1.selected_breasts_size = NONE_CHOICE.into();
    p1.attire_mode = RANDOM_CHOICE.into();
    p1.action_mode = RANDOM_CHOICE.into();
    p1.scene_mode = LOCATIONS_CHOICE.into();
    p1.ears_mode = EARS_RARE_CHOICE.into();
    p1.hair_color = true;
    p1.hair_styles = true;
    p1.eyes = true;
    p1.face_and_expression = true;
    p1.legwear = true;
    p1.footwear = true;

    let mut p2 = empty_core();
    p2.selected_hair_length = RANDOM_CHOICE.into();
    p2.selected_breasts_size = RANDOM_CHOICE.into();
    p2.attire_mode = TOPS_BOTTOMS_CHOICE.into();
    p2.action_mode = GESTURES_CHOICE.into();
    p2.scene_mode = BACKGROUNDS_CHOICE.into();
    p2.ears_mode = EARS_RARE_CHOICE.into();
    p2.hair_color = true;
    p2.hair_styles = true;
    p2.accessories = true;
    p2.eyes = true;
    p2.face_and_expression = true;
    p2.legwear = true;
    p2.footwear = true;

    let mut p3 = empty_core();
    p3.attire_mode = RANDOM_CHOICE.into();
    p3.action_mode = POSTURE_CHOICE.into();
    p3.scene_mode = RANDOM_CHOICE.into();
    p3.ears_mode = EARS_RARE_CHOICE.into();
    p3.hair_color = true;
    p3.hair_styles = true;
    p3.accessories = true;
    p3.legwear = true;
    p3.footwear = true;

    vec![
        GachaPreset {
            id: "preset_default_full".into(),
            name: "均衡随机".into(),
            options: p1,
        },
        GachaPreset {
            id: "preset_default_character".into(),
            name: "人设外貌".into(),
            options: p2,
        },
        GachaPreset {
            id: "preset_default_outfit".into(),
            name: "服装展示".into(),
            options: p3,
        },
    ]
}

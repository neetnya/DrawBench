use crate::core::settings::SettingsStore;
use serde::{Deserialize, Serialize};
use url::Url;

pub const MODULE_ID: &str = "quick-search";
const PLACEHOLDER: &str = "搜索词";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSearchTarget {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub template: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSearchSettings {
    #[serde(default)]
    pub targets: Vec<QuickSearchTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

impl QuickSearchSettings {
    pub fn load(store: &SettingsStore) -> Self {
        let mut s = store.get::<Self>(MODULE_ID).unwrap_or_default();
        s.targets.retain(|t| !t.template.trim().is_empty());
        if s.targets.is_empty() {
            if let Some(paths) = s.paths.take() {
                for template in paths {
                    if template.trim().is_empty() {
                        continue;
                    }
                    let name = Url::parse(&template)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.to_string()))
                        .filter(|h| !h.is_empty())
                        .unwrap_or_else(|| format!("搜索 {}", s.targets.len() + 1));
                    s.targets.push(QuickSearchTarget { name, template });
                }
            }
        }
        s.paths = None;
        s
    }

    pub fn save(&self, store: &SettingsStore) -> Result<(), String> {
        let mut clean = Self {
            targets: self.targets.clone(),
            paths: None,
        };
        clean.targets.retain(|t| !t.template.trim().is_empty());
        store.set(MODULE_ID, &clean)
    }
}

pub fn build_address(template: &str, query: &str) -> String {
    template.replace(PLACEHOLDER, &urlencoding::encode(query))
}

pub fn is_web_address(address: &str) -> bool {
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https") && url.host_str().map(|h| !h.is_empty()).unwrap_or(false)
}

pub fn is_valid_template(template: &str) -> bool {
    !template.trim().is_empty()
        && template.contains(PLACEHOLDER)
        && is_web_address(&build_address(template, "q"))
}

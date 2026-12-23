// Imports
use super::{Background, Format, Layout};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(into = "StoredConfig", from = "StoredConfig")]
pub struct DocumentConfig {
    pub format: Format,
    pub background: Background,
    pub layout: Layout,
}

// Encode the lab option separately so regular Rnote can still open the
// document as fixed pages. The original paper dimensions stay unchanged.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename = "document_config")]
struct StoredConfig {
    format: Format,
    background: Background,
    #[serde(alias = "expand_mode")]
    layout: Layout,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    writable_margin: bool,
}

impl From<DocumentConfig> for StoredConfig {
    fn from(config: DocumentConfig) -> Self {
        let writable_margin = config.layout.writable_margin();
        Self {
            format: config.format,
            background: config.background,
            layout: if writable_margin {
                Layout::FixedSize
            } else {
                config.layout
            },
            writable_margin,
        }
    }
}

impl From<StoredConfig> for DocumentConfig {
    fn from(config: StoredConfig) -> Self {
        Self {
            format: config.format,
            background: config.background,
            layout: if config.writable_margin && config.layout == Layout::FixedSize {
                Layout::FixedWithMargin
            } else {
                config.layout
            },
        }
    }
}

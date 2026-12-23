use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipPayload {
    Text { content: String },
    Files { paths: Vec<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipEntry {
    pub timestamp: u64,
    pub payload: ClipPayload,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ClipStore {
    pub entries: Vec<ClipEntry>,
}

impl ClipStore {
    pub fn store_path() -> Result<PathBuf> {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        let dir = base.join("clip-persist");
        fs::create_dir_all(&dir)?;
        Ok(dir.join("clipboard_history.json"))
    }

    pub fn load() -> Self {
        let Ok(path) = Self::store_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::store_path()?;
        let tmp = path.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, data)?;
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn push(&mut self, payload: ClipPayload, max_items: usize) -> Result<bool> {
        // Evitar duplicados consecutivos identicos
        if let Some(last) = self.entries.first() {
            if last.payload == payload {
                return Ok(false);
            }
        }

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        self.entries.insert(0, ClipEntry { timestamp, payload });
        self.entries.truncate(max_items);
        self.save()?;
        Ok(true)
    }

    pub fn latest(&self) -> Option<&ClipEntry> {
        self.entries.first()
    }
}

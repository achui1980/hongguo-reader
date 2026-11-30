use crate::local_books::ImportError;
use serde::Deserialize;

pub(crate) const MAX_SOURCE_BYTES: usize = 256 * 1024;

pub struct SourceConfig {
    pub name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    id: String,
    name: String,
    adapter: String,
}

pub fn parse_source_config(bytes: &[u8]) -> Result<SourceConfig, ImportError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(ImportError::TooLarge);
    }
    let wire: Manifest = serde_json::from_slice(bytes).map_err(|_| ImportError::SourceConfig)?;
    if wire.version != 1 || wire.id != "hongguo" || wire.adapter != "hongguo" {
        return Err(ImportError::SourceConfig);
    }
    let name = wire.name.trim();
    if !(1..=80).contains(&name.chars().count()) {
        return Err(ImportError::InvalidName);
    }
    Ok(SourceConfig { name: name.into() })
}

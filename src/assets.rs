//! Uygulama varlıkları: resources/ klasöründen görsel ve ikon okur.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

pub struct VelaAssets {
    pub base: PathBuf,
}

impl AssetSource for VelaAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let clean = path.replace('\\', "/");
        let clean = clean.trim_start_matches('/');
        let full = self.base.join(clean);
        match fs::read(&full) {
            Ok(bytes) => Ok(Some(Cow::Owned(bytes))),
            Err(_) => Ok(None),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let dir = self.base.join(path);
        let mut names: Vec<SharedString> = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .map(SharedString::from)
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        Ok(names)
    }
}

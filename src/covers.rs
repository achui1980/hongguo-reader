//! Bounded, unsigned HTTPS cover downloads, isolated from the reading worker.
use eframe::egui::{self, ColorImage, TextureHandle};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::mpsc,
    time::Duration,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHE: usize = 64;

pub fn decode_cover(bytes: &[u8]) -> Option<ColorImage> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.thumbnail(256, 384).to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

fn client() -> Option<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(5));
    let root = std::env::var_os("HG_READER_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                std::path::PathBuf::from(h).join("Library/Application Support/hongguo-reader-demo")
            })
        })?;
    let config: HashMap<String, std::path::PathBuf> =
        match std::fs::File::open(root.join("runtime.json")) {
            Ok(file) => serde_json::from_reader(file.take(65537)).ok()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(_) => return None,
        };
    if let Some(path) = std::env::var_os("HG_CA_CERT")
        .map(std::path::PathBuf::from)
        .or_else(|| config.get("HG_CA_CERT").cloned())
    {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 1024 * 1024 {
            return None;
        }
        builder = builder.add_root_certificate(reqwest::Certificate::from_pem(&bytes).ok()?);
    }
    builder.build().ok()
}

fn fetch(client: &reqwest::blocking::Client, url: &str) -> Option<ColorImage> {
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    decode_cover(&bytes)
}

enum Entry {
    Pending,
    Ready(TextureHandle),
    Failed,
}
type CoverResult = (String, Option<ColorImage>);
#[derive(Default)]
pub struct Covers {
    cache: HashMap<String, Entry>,
    channel: Option<(mpsc::SyncSender<String>, mpsc::Receiver<CoverResult>)>,
}
impl Covers {
    pub fn texture(&mut self, ctx: &egui::Context, url: &str) -> Option<TextureHandle> {
        if !url.starts_with("https://") {
            return None;
        }
        if self.channel.is_none() {
            let (tx, requests) = mpsc::sync_channel::<String>(16);
            let (results, rx) = mpsc::sync_channel(16);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let client = client();
                while let Ok(url) = requests.recv() {
                    let image = client.as_ref().and_then(|c| fetch(c, &url));
                    if results.send((url, image)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            self.channel = Some((tx, rx));
        }
        let (tx, rx) = self.channel.as_ref()?;
        while let Ok((url, image)) = rx.try_recv() {
            if self.cache.contains_key(&url) {
                let entry = image
                    .map(|i| {
                        Entry::Ready(ctx.load_texture(
                            "book-cover",
                            i,
                            egui::TextureOptions::LINEAR,
                        ))
                    })
                    .unwrap_or(Entry::Failed);
                self.cache.insert(url, entry);
            }
        }
        if !self.cache.contains_key(url) {
            if self.cache.len() >= MAX_CACHE {
                let key = self
                    .cache
                    .iter()
                    .find(|(_, e)| !matches!(e, Entry::Pending))
                    .map(|(k, _)| k.clone());
                if let Some(key) = key {
                    self.cache.remove(&key);
                } else {
                    return None;
                }
            }
            if tx.try_send(url.to_owned()).is_ok() {
                self.cache.insert(url.to_owned(), Entry::Pending);
            }
        }
        match self.cache.get(url) {
            Some(Entry::Ready(texture)) => Some(texture.clone()),
            _ => None,
        }
    }
}

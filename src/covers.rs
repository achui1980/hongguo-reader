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

/// Encode an already bounded decoded thumbnail for a WebView, never raw remote content.
pub fn thumbnail_png(decoded: ColorImage) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let pixels: Vec<u8> = decoded
        .pixels
        .iter()
        .flat_map(|color| color.to_srgba_unmultiplied())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &pixels,
            decoded.size[0] as u32,
            decoded.size[1] as u32,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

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
    let root = crate::library::data_root()?;
    client_in_directory(&root)
}

/// Build the unsigned cover client using the caller's selected library only.
pub fn client_in_directory(root: &std::path::Path) -> Option<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(5));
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

pub fn fetch(client: &reqwest::blocking::Client, url: &str) -> Option<ColorImage> {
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

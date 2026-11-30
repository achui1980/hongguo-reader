use crate::local_books::ImportError;
use percent_encoding::percent_decode_str;
use reqwest::{Url, blocking::Client, header::CONTENT_TYPE, redirect::Policy};
use std::{io::Read, time::Duration};

pub(crate) struct Downloaded {
    pub bytes: Vec<u8>,
    pub name: String,
}

fn allowed(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.host().is_some()
}

pub(crate) fn download(url: &str, limit: usize) -> Result<Downloaded, ImportError> {
    let url = Url::parse(url.trim()).map_err(|_| ImportError::Url)?;
    if !allowed(&url) { return Err(ImportError::Url); }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() > 5 || !allowed(attempt.url()) {
                attempt.error("unsupported import redirect")
            } else {
                attempt.follow()
            }
        }))
        .build().map_err(|_| ImportError::Download)?;
    let response = client.get(url).send().and_then(|r| r.error_for_status()).map_err(|_| ImportError::Download)?;
    if !response.status().is_success() { return Err(ImportError::Download); }
    if response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| {
        let mime = v.split(';').next().unwrap_or_default().trim();
        mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
    }) { return Err(ImportError::Format(crate::local_books::LocalBookError::InvalidFormat)); }
    if response.content_length().is_some_and(|len| len > limit as u64) {
        return Err(ImportError::TooLarge);
    }
    let name = response.url().path_segments().and_then(|mut s| s.next_back())
        .and_then(|s| percent_decode_str(s).decode_utf8().ok())
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\', '\0']))
        .map_or_else(|| "下载书籍".into(), |s| s.into_owned());
    let mut bytes = Vec::new();
    response.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|_| ImportError::Download)?;
    if bytes.len() > limit { return Err(ImportError::TooLarge); }
    Ok(Downloaded { bytes, name })
}

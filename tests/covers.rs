use hongguo_reader_demo::covers::decode_cover;
use std::io::Cursor;

#[test]
fn cover_client_uses_explicit_root_and_refuses_plain_http() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("runtime.json"), b"not json").unwrap();
    assert!(hongguo_reader_demo::covers::client_in_directory(directory.path()).is_none());
    std::fs::remove_file(directory.path().join("runtime.json")).unwrap();
    let client = hongguo_reader_demo::covers::client_in_directory(directory.path()).unwrap();
    assert!(
        client
            .get("http://127.0.0.1:1/cover")
            .send()
            .unwrap_err()
            .is_builder()
    );
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn cover_decoding_limits_size_and_rejects_non_images() {
    assert!(decode_cover(b"not an image").is_none());
    assert!(decode_cover(&vec![0; 8 * 1024 * 1024 + 1]).is_none());
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(600, 900)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let decoded = decode_cover(png.get_ref()).unwrap();
    assert!(decoded.size[0] <= 256 && decoded.size[1] <= 384);
    let mut oversized = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(4097, 1)
        .write_to(&mut oversized, image::ImageFormat::Png)
        .unwrap();
    assert!(decode_cover(oversized.get_ref()).is_none());
}

#[test]
fn webview_cover_thumbnail_preserves_unmultiplied_alpha() {
    let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 128]));
    let mut original = Cursor::new(Vec::new());
    image
        .write_to(&mut original, image::ImageFormat::Png)
        .unwrap();
    let thumbnail =
        hongguo_reader_demo::covers::thumbnail_png(decode_cover(original.get_ref()).unwrap())
            .unwrap();
    let decoded = image::load_from_memory(&thumbnail).unwrap().to_rgba8();
    assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 128]);
}

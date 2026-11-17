use hongguo_reader_demo::covers::decode_cover;
use std::io::Cursor;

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

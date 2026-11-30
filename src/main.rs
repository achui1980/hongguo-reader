fn main() {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 780.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "栖读 · 私人的阅读时光",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(eframe::egui::Visuals::light());
            let root = hongguo_reader_demo::library::data_root()
                .ok_or_else(|| std::io::Error::other("无法确定本地数据目录"))?;
            let library = hongguo_reader_demo::library::Library::open(
                root.join("library.json"),
            )
            .map_err(|_| {
                std::io::Error::other("本地书架无法读取，请保留 library.json 并检查文件。")
            })?;
            let worker = hongguo_reader_demo::worker::WorkerHandle::start_with_cache(
                cc.egui_ctx.clone(), root.join("reader-cache.sqlite"),
            );
            Ok(Box::new(
                hongguo_reader_demo::app::ReaderApp::new(worker).with_library(library),
            ))
        }),
    );
    if result.is_err() {
        eprintln!("Reader window could not start");
        std::process::exit(1);
    }
}

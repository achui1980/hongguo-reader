fn main() {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 780.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Hongguo Reader",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(eframe::egui::Visuals::light());
            let worker = hongguo_reader_demo::worker::WorkerHandle::start(cc.egui_ctx.clone());
            Ok(Box::new(hongguo_reader_demo::app::ReaderApp::new(worker)))
        }),
    );
    if result.is_err() {
        eprintln!("Reader window could not start");
        std::process::exit(1);
    }
}

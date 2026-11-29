//! MuralMuretas: organizador de desktop tipo "Fences" para o Cinnamon (X11).

mod app;
mod config;
mod fence;
mod icons;
mod item;
mod launcher;
mod x11;

use eframe::egui;

fn main() -> eframe::Result {
    // Uma única janela transparente cobrindo a área de trabalho (sem os painéis).
    let area = x11::work_area().unwrap_or_else(|e| {
        eprintln!("muralmuretas: não consegui ler a área de trabalho ({e}); usando 1280x720");
        x11::Geometry { x: 0, y: 0, width: 1280, height: 720 }
    });

    let viewport = egui::ViewportBuilder::default()
        .with_title("MuralMuretas")
        .with_app_id("muralmuretas")
        .with_decorations(false)
        .with_transparent(true)
        .with_position([area.x as f32, area.y as f32])
        .with_inner_size([area.width as f32, area.height as f32]);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "muralmuretas",
        options,
        Box::new(move |cc| Ok(Box::new(app::MuralMuretasApp::new(cc, area)))),
    )
}

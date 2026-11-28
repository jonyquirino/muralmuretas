mod x11;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

struct CercasApp {
    desktop: Option<x11::DesktopWindow>,
    hints_pending: bool,
}

impl CercasApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let desktop = x11_window_id(cc).and_then(|xid| match x11::DesktopWindow::new(xid) {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!("[cercas] falha ao conectar no X11: {e}");
                None
            }
        });

        // Aqui a janela ainda está oculta (o eframe só a mostra após o 1º frame).
        if let Some(d) = &desktop
            && let Err(e) = d.set_initial_hints()
        {
            eprintln!("[cercas] falha nos hints iniciais: {e}");
        }

        Self {
            hints_pending: desktop.is_some(),
            desktop,
        }
    }
}

impl eframe::App for CercasApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Reforço: assim que a janela estiver mapeada, pede os estados ao Muffin.
        if self.hints_pending
            && let Some(d) = &self.desktop
        {
            match d.request_hints_if_mapped() {
                Ok(true) => self.hints_pending = false,
                Ok(false) => ctx.request_repaint(), // tenta de novo no próximo frame
                Err(e) => {
                    eprintln!("[cercas] falha ao enviar hints: {e}");
                    self.hints_pending = false;
                }
            }
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let fence = egui::Frame::new()
            .fill(egui::Color32::from_black_alpha(140))
            .stroke(egui::Stroke::new(
                1.0_f32,
                egui::Color32::from_white_alpha(40),
            ))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(10));

        egui::CentralPanel::default().frame(fence).show(ctx, |ui| {
            ui.label(egui::RichText::new("Cerca 1").strong().size(15.0));
            ui.separator();
        });
    }

    // Fundo 100% transparente: só a "cerca" desenhada aparece.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }
}

/// Extrai o XID da janela nativa criada pelo winit.
fn x11_window_id(cc: &eframe::CreationContext<'_>) -> Option<u32> {
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => {
            eprintln!("[cercas] sessão não é X11; hints ignorados");
            None
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cercas")
            .with_app_id("cercas")
            .with_position([60.0, 60.0])
            .with_inner_size([320.0, 240.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false),
        ..Default::default()
    };

    eframe::run_native(
        "Cercas",
        options,
        Box::new(|cc| Ok(Box::new(CercasApp::new(cc)))),
    )
}

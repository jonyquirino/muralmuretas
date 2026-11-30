//! Uma única janela transparente do tamanho da área de trabalho, presa ao
//! desktop. Cada mureta é uma área do egui dentro dela, e a região de entrada
//! (XShape) cobre só as muretas: fora delas o clique vai para o desktop do Nemo.

use std::collections::HashSet;
use std::error::Error;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui::{self, Order, Rect, ViewportCommand, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::config::Config;
use crate::fence::{self, Action, Fence};
use crate::icons::IconCache;
use crate::item::Pick;
use crate::launcher;
use crate::x11::{DesktopWindow, Geometry};

pub struct MuralMuretasApp {
    x11: Option<DesktopWindow>,
    config: Config,
    config_path: Option<PathBuf>,
    /// Janela mapeada e com hints: só então a geometria é confiável.
    ready: bool,
    was_focused: bool,
    /// Última região de entrada enviada ao X (pixels), para não repetir.
    input_region: Vec<[i32; 4]>,
    /// Texturas dos ícones do tema.
    icons: IconCache,
    /// Seletor do zenity aberto: (id da mureta, resposta da thread).
    picker: Option<(u64, Receiver<Vec<PathBuf>>)>,
}

impl MuralMuretasApp {
    pub fn new(cc: &eframe::CreationContext<'_>, work_area: Geometry) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);

        let config_path = Config::path();
        let mut config = config_path.as_deref().map(Config::load).unwrap_or_default();
        fix_duplicate_ids(&mut config.fences);

        Self {
            x11: attach_x11(cc, work_area),
            config,
            config_path,
            ready: false,
            was_focused: false,
            input_region: Vec::new(),
            icons: IconCache::new(),
            picker: None,
        }
    }

    /// Repete o pedido de hints até a janela estar mapeada (como na Etapa 1).
    fn window_mapped(&self, ctx: &egui::Context) -> bool {
        let Some(x11) = &self.x11 else { return true };
        match x11.request_hints_if_mapped() {
            Ok(true) => true,
            Ok(false) => {
                ctx.request_repaint();
                false
            }
            Err(e) => {
                eprintln!("muralmuretas: erro ao aplicar hints: {e}");
                true
            }
        }
    }

    /// Primeira vez com geometria confiável: cria a mureta padrão (se não houver)
    /// e traz para dentro da tela muretas que ficaram fora (ex.: monitor removido).
    fn on_ready(&mut self, bounds: Rect) {
        let mut changed = false;
        if self.config.fences.is_empty() {
            let rect = Rect::from_min_size(bounds.min + vec2(40.0, 40.0), fence::DEFAULT_SIZE);
            self.config.fences.push(Fence::new(self.next_id(), "Mureta 1", rect));
            changed = true;
        }
        for fence in &mut self.config.fences {
            changed |= fence.clamp_to(bounds);
        }
        if changed {
            self.save();
        }
    }

    fn handle(&mut self, ctx: &egui::Context, index: usize, action: Action, bounds: Rect) {
        match action {
            Action::None => return,
            Action::Changed => {}
            Action::NewFence => {
                let id = self.next_id();
                let near = self.config.fences[index].rect();
                let mut new = Fence::new(id, format!("Mureta {id}"), near.translate(vec2(24.0, 24.0)));
                new.clamp_to(bounds);
                self.config.fences.push(new);
            }
            Action::Close => {
                self.config.fences.remove(index);
            }
            Action::AddItems(pick) => {
                let fence_id = self.config.fences[index].id;
                self.start_picker(fence_id, pick);
                return; // salva quando o seletor responder
            }
            Action::Quit => {
                ctx.send_viewport_cmd(ViewportCommand::Close); // on_exit salva
                return;
            }
        }
        self.save();
        ctx.request_repaint();
    }

    /// Abre o zenity em outra thread (um seletor por vez).
    fn start_picker(&mut self, fence_id: u64, pick: Pick) {
        if self.picker.is_some() {
            return;
        }
        self.picker = Some((fence_id, launcher::pick_paths(pick)));
    }

    /// Confere se o seletor respondeu; enquanto não, repinta de vez em quando.
    fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some((fence_id, rx)) = &self.picker else { return };
        let paths = match rx.try_recv() {
            Ok(paths) => paths,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        let fence_id = *fence_id;
        self.picker = None;

        // A mureta pode ter sido fechada enquanto o seletor estava aberto.
        let Some(fence) = self.config.fences.iter_mut().find(|f| f.id == fence_id) else {
            return;
        };
        if fence.add_paths(paths) {
            self.save();
            ctx.request_repaint();
        }
    }

    /// Clicar no desktop (fora das muretas) tira o foco da janela:
    /// fecha menus abertos e confirma renomeações pendentes.
    fn handle_focus_loss(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        if self.was_focused && !focused {
            egui::Popup::close_all(ctx);
            let mut changed = false;
            for fence in &mut self.config.fences {
                changed |= fence.commit_rename();
            }
            if changed {
                self.save();
            }
            ctx.request_repaint();
        }
        self.was_focused = focused;
    }

    /// Região de entrada = muretas + menus/tooltips abertos.
    fn update_input_region(&mut self, ctx: &egui::Context, bounds: Rect) {
        let Some(x11) = &self.x11 else { return };
        let offset = bounds.min.to_vec2();
        let mut rects: Vec<Rect> = self
            .config
            .fences
            .iter()
            .map(|f| f.rect().translate(-offset))
            .collect();

        let popups: Vec<Rect> = ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|layer| layer.order > Order::Middle)
                .filter_map(|layer| m.area_rect(layer.id))
                .collect()
        });
        if !popups.is_empty() {
            // Menus fecham sem gerar evento; repinta para tirá-los da região.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        rects.extend(popups);

        let ppp = ctx.pixels_per_point();
        let region: Vec<[i32; 4]> = rects.iter().map(|r| to_pixels(*r, ppp)).collect();
        if region != self.input_region {
            if let Err(e) = x11.set_input_region(&region) {
                eprintln!("muralmuretas: erro ao definir região de entrada: {e}");
            }
            self.input_region = region;
        }
    }

    fn next_id(&self) -> u64 {
        self.config.fences.iter().map(|f| f.id).max().unwrap_or(0) + 1
    }

    fn save(&self) {
        let Some(path) = &self.config_path else { return };
        if let Err(e) = self.config.save(path) {
            eprintln!("muralmuretas: erro ao salvar {}: {e}", path.display());
        }
    }
}

impl eframe::App for MuralMuretasApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4] // fundo 100% transparente
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Área da janela em coordenadas absolutas da tela (pontos).
        let bounds = ctx
            .input(|i| i.viewport().inner_rect)
            .unwrap_or_else(|| ctx.content_rect());

        if !self.ready {
            if !self.window_mapped(ctx) {
                return;
            }
            self.ready = true;
            self.on_ready(bounds);
        }

        self.icons.begin_frame();
        self.poll_picker(ctx);

        let can_close = self.config.fences.len() > 1;
        let mut pending = None;
        for (index, fence) in self.config.fences.iter_mut().enumerate() {
            let action = fence.show(ctx, bounds, can_close, &mut self.icons);
            if action != Action::None {
                pending = Some((index, action));
            }
        }
        if let Some((index, action)) = pending {
            self.handle(ctx, index, action, bounds);
        }

        self.handle_focus_loss(ctx);
        self.update_input_region(ctx, bounds);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        for fence in &mut self.config.fences {
            fence.commit_rename();
        }
        Self::save(self);
    }
}

/// Pega o ID X11 da janela do eframe e aplica os hints antes de ela aparecer.
fn attach_x11(cc: &eframe::CreationContext<'_>, work_area: Geometry) -> Option<DesktopWindow> {
    let Some(window) = x11_window_id(cc) else {
        eprintln!("muralmuretas: a janela não é X11; os hints do desktop não serão aplicados");
        return None;
    };
    let attach = || -> Result<DesktopWindow, Box<dyn Error>> {
        let desktop = DesktopWindow::new(window)?;
        desktop.set_initial_hints(work_area)?;
        Ok(desktop)
    };
    attach()
        .inspect_err(|e| eprintln!("muralmuretas: falha ao configurar a janela no X11: {e}"))
        .ok()
}

fn x11_window_id(cc: &eframe::CreationContext<'_>) -> Option<u32> {
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

/// IDs repetidos (config editada à mão) quebrariam os IDs do egui: renumera.
fn fix_duplicate_ids(fences: &mut [Fence]) {
    let mut seen = HashSet::new();
    if fences.iter().all(|f| seen.insert(f.id)) {
        return;
    }
    for (i, fence) in fences.iter_mut().enumerate() {
        fence.id = i as u64 + 1;
    }
}

/// Pontos do egui -> retângulo em pixels [x, y, largura, altura], arredondado para fora.
fn to_pixels(r: Rect, ppp: f32) -> [i32; 4] {
    let x0 = (r.min.x * ppp).floor() as i32;
    let y0 = (r.min.y * ppp).floor() as i32;
    let x1 = (r.max.x * ppp).ceil() as i32;
    let y1 = (r.max.y * ppp).ceil() as i32;
    [x0, y0, x1 - x0, y1 - y0]
}

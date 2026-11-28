//! Uma cerca: retângulo translúcido com barra de título.
//! Título: arrastar move, duplo clique renomeia. Bordas e cantos redimensionam.
//! Botão direito abre o menu; "+" e "×" aparecem ao passar o mouse.

use eframe::egui::{
    self, Align, Align2, Area, Button, Color32, CornerRadius, CursorIcon, FontId, Id, Key,
    Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
    pos2, vec2,
};
use serde::{Deserialize, Serialize};

pub const MIN_SIZE: Vec2 = vec2(160.0, 90.0);
pub const DEFAULT_SIZE: Vec2 = vec2(320.0, 220.0);

const TITLE_H: f32 = 28.0;
const EDGE: f32 = 6.0; // espessura das bordas de redimensionamento
const CORNER: f32 = 14.0; // lado dos cantos de redimensionamento
const RADIUS: u8 = 6;
const BUTTONS_W: f32 = 60.0; // espaço dos botões "+" e "×" no título

/// Zonas de redimensionamento (hx, hy): -1 = esquerda/topo, 1 = direita/baixo.
/// Os cantos vêm por último para ficarem por cima das bordas.
const ZONES: [(i8, i8); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// O que a cerca pede ao app depois de um frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Posição, tamanho ou título mudou: salvar.
    Changed,
    NewFence,
    Close,
    Quit,
}

#[derive(Serialize, Deserialize)]
pub struct Fence {
    pub id: u64,
    pub title: String,
    /// Posição e tamanho em pontos, em coordenadas absolutas da tela.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,

    /// Retângulo no início do arrasto/redimensionamento atual.
    #[serde(skip)]
    drag_start: Option<Rect>,
    /// Texto em edição enquanto renomeia.
    #[serde(skip)]
    rename: Option<String>,
    /// Mostrando "Fechar? Sim/Não" no título.
    #[serde(skip)]
    confirm_close: bool,
}

impl Fence {
    pub fn new(id: u64, title: impl Into<String>, rect: Rect) -> Self {
        let mut fence = Self {
            id,
            title: title.into(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            drag_start: None,
            rename: None,
            confirm_close: false,
        };
        fence.set_rect(rect);
        fence
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_size(pos2(self.x, self.y), vec2(self.width, self.height))
    }

    /// Arredonda para pontos inteiros (deixa o TOML limpo).
    fn set_rect(&mut self, r: Rect) {
        self.x = r.min.x.round();
        self.y = r.min.y.round();
        self.width = r.width().round();
        self.height = r.height().round();
    }

    /// Garante tamanho mínimo e a cerca inteira dentro de `bounds`.
    /// Retorna `true` se algo mudou.
    pub fn clamp_to(&mut self, bounds: Rect) -> bool {
        let old = self.rect();
        let size = old.size().max(MIN_SIZE).min(bounds.size());
        let min = old.min.max(bounds.min).min(bounds.max - size);
        self.set_rect(Rect::from_min_size(min, size));
        self.rect() != old
    }

    /// Aplica o nome em edição, se houver. Retorna `true` se o título mudou.
    pub fn commit_rename(&mut self) -> bool {
        let Some(text) = self.rename.take() else { return false };
        let text = text.trim();
        if text.is_empty() || text == self.title {
            return false;
        }
        self.title = text.to_owned();
        true
    }

    fn start_rename(&mut self) {
        self.confirm_close = false;
        self.rename = Some(self.title.clone());
    }

    fn ask_close(&mut self) {
        self.rename = None;
        self.confirm_close = true;
    }

    /// Desenha a cerca. `bounds` = área da janela em coordenadas absolutas.
    pub fn show(&mut self, ctx: &egui::Context, bounds: Rect, can_close: bool) -> Action {
        let id = Id::new(("cerca", self.id));
        let local = self.rect().translate(-bounds.min.to_vec2());
        Area::new(id)
            .fixed_pos(local.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| self.ui(ui, id, bounds, can_close))
            .inner
    }

    fn ui(&mut self, ui: &mut Ui, id: Id, bounds: Rect, can_close: bool) -> Action {
        let offset = bounds.min.to_vec2();
        let mut action = Action::None;

        // 1) Interações. O que é registrado depois fica "por cima".
        let rect = self.rect().translate(-offset);
        let body = ui.allocate_rect(rect, Sense::click());
        let title = ui.interact(title_bar(rect), id.with("titulo"), Sense::click_and_drag());

        if self.drag(&title, |start, delta| moved(start, delta, bounds)) {
            action = Action::Changed;
        }
        if title.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if title.double_clicked() {
            self.start_rename();
        }

        for (i, (hx, hy)) in ZONES.into_iter().enumerate() {
            let zone = ui.interact(zone_rect(rect, hx, hy), id.with(("borda", i)), Sense::drag());
            if zone.hovered() || zone.dragged() {
                ui.ctx().set_cursor_icon(resize_cursor(hx, hy));
            }
            if self.drag(&zone, |start, delta| resized(start, delta, hx, hy, bounds)) {
                action = Action::Changed;
            }
        }

        // 2) Fundo, já com a posição/tamanho deste frame.
        let rect = self.rect().translate(-offset);
        let title_rect = title_bar(rect);
        let hovered = ui.rect_contains_pointer(rect) || self.drag_start.is_some();
        let border = Stroke::new(1.0, Color32::from_white_alpha(if hovered { 90 } else { 40 }));
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(RADIUS),
            Color32::from_black_alpha(110),
            border,
            StrokeKind::Inside,
        );
        painter.rect_filled(
            title_rect,
            CornerRadius { nw: RADIUS, ne: RADIUS, sw: 0, se: 0 },
            Color32::from_black_alpha(70),
        );
        painter.hline(rect.x_range(), title_rect.bottom(), border);

        // 3) Título: texto, campo de renomear ou confirmação de fechar.
        let show_buttons = hovered && !self.confirm_close && self.rename.is_none();
        let margin = if show_buttons { BUTTONS_W } else { 8.0 };
        let text_rect = title_rect.shrink2(vec2(margin, 0.0));
        if self.confirm_close {
            action = self.confirm_ui(ui, title_rect).unwrap_or(action);
        } else if self.rename.is_some() {
            if self.rename_ui(ui, text_rect) {
                action = Action::Changed;
            }
        } else {
            ui.painter_at(text_rect).text(
                text_rect.center(),
                Align2::CENTER_CENTER,
                &self.title,
                FontId::proportional(14.0),
                Color32::WHITE,
            );
        }

        // 4) Botões que aparecem com o mouse por cima.
        if show_buttons {
            let close_rect = Rect::from_center_size(
                pos2(title_rect.right() - 24.0, title_rect.center().y),
                vec2(20.0, 20.0),
            );
            let new_rect = close_rect.translate(vec2(-22.0, 0.0));
            if title_button(ui, new_rect, "+", "Nova cerca").clicked() {
                action = Action::NewFence;
            }
            if can_close && title_button(ui, close_rect, "×", "Fechar cerca").clicked() {
                self.ask_close();
            }
        }

        // 5) Menu do botão direito (no corpo e no título).
        body.context_menu(|ui| self.menu(ui, can_close, &mut action));
        title.context_menu(|ui| self.menu(ui, can_close, &mut action));

        action
    }

    /// Arrasto genérico: guarda o retângulo inicial e aplica o deslocamento
    /// total desde o clique (não "escorrega" quando bate no limite).
    /// Retorna `true` quando o arrasto termina com mudança.
    fn drag(&mut self, resp: &Response, apply: impl FnOnce(Rect, Vec2) -> Rect) -> bool {
        if resp.drag_started() {
            self.drag_start = Some(self.rect());
        }
        let Some(start) = self.drag_start else { return false };
        if let Some(delta) = resp.total_drag_delta() {
            self.set_rect(apply(start, delta));
        }
        if resp.drag_stopped() {
            self.drag_start = None;
            return self.rect() != start;
        }
        false
    }

    /// Campo de texto no título. Enter ou clique fora confirma; Esc cancela.
    fn rename_ui(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let Some(text) = self.rename.as_mut() else { return false };
        let edit = TextEdit::singleline(text)
            .horizontal_align(Align::Center)
            .font(FontId::proportional(14.0))
            .desired_width(rect.width());
        let resp = ui.put(rect.shrink2(vec2(0.0, 3.0)), edit);
        if resp.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.rename = None;
                return false;
            }
            return self.commit_rename();
        }
        if !resp.has_focus() {
            resp.request_focus();
        }
        false
    }

    fn confirm_ui(&mut self, ui: &mut Ui, rect: Rect) -> Option<Action> {
        let mut result = None;
        let builder = UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.label(RichText::new("Fechar?").color(Color32::WHITE));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Não").clicked() {
                    self.confirm_close = false;
                }
                if ui.small_button("Sim").clicked() {
                    result = Some(Action::Close);
                }
            });
        });
        result
    }

    fn menu(&mut self, ui: &mut Ui, can_close: bool, action: &mut Action) {
        if ui.button("Renomear").clicked() {
            self.start_rename();
            ui.close();
        }
        if ui.button("Nova cerca").clicked() {
            *action = Action::NewFence;
            ui.close();
        }
        if ui
            .add_enabled(can_close, Button::new("Fechar cerca"))
            .on_disabled_hover_text("A última cerca não pode ser fechada")
            .clicked()
        {
            self.ask_close();
            ui.close();
        }
        ui.separator();
        if ui.button("Sair do MuralMuretas").clicked() {
            *action = Action::Quit;
            ui.close();
        }
    }
}

fn title_bar(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_H))
}

fn title_button(ui: &mut Ui, rect: Rect, label: &str, tip: &str) -> Response {
    let button = Button::new(RichText::new(label).size(16.0).color(Color32::WHITE)).frame(false);
    ui.put(rect, button).on_hover_text(tip)
}

fn zone_rect(r: Rect, hx: i8, hy: i8) -> Rect {
    let t = if hx != 0 && hy != 0 { CORNER } else { EDGE };
    let (x0, x1) = match hx {
        -1 => (r.left(), r.left() + t),
        1 => (r.right() - t, r.right()),
        _ => (r.left() + CORNER, r.right() - CORNER),
    };
    let (y0, y1) = match hy {
        -1 => (r.top(), r.top() + t),
        1 => (r.bottom() - t, r.bottom()),
        _ => (r.top() + CORNER, r.bottom() - CORNER),
    };
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

fn resize_cursor(hx: i8, hy: i8) -> CursorIcon {
    match (hx, hy) {
        (-1, -1) => CursorIcon::ResizeNorthWest,
        (1, -1) => CursorIcon::ResizeNorthEast,
        (-1, 1) => CursorIcon::ResizeSouthWest,
        (1, 1) => CursorIcon::ResizeSouthEast,
        (_, 0) => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::ResizeVertical,
    }
}

/// Move mantendo a cerca inteira dentro de `bounds`.
fn moved(start: Rect, delta: Vec2, bounds: Rect) -> Rect {
    let size = start.size();
    let min = (start.min + delta).max(bounds.min).min(bounds.max - size);
    Rect::from_min_size(min, size)
}

/// Move só as bordas pedidas, respeitando o tamanho mínimo e `bounds`.
fn resized(start: Rect, d: Vec2, hx: i8, hy: i8, bounds: Rect) -> Rect {
    let mut r = start;
    match hx {
        -1 => r.min.x = (start.min.x + d.x).max(bounds.min.x).min(start.max.x - MIN_SIZE.x),
        1 => r.max.x = (start.max.x + d.x).min(bounds.max.x).max(start.min.x + MIN_SIZE.x),
        _ => {}
    }
    match hy {
        -1 => r.min.y = (start.min.y + d.y).max(bounds.min.y).min(start.max.y - MIN_SIZE.y),
        1 => r.max.y = (start.max.y + d.y).min(bounds.max.y).max(start.min.y + MIN_SIZE.y),
        _ => {}
    }
    r
}

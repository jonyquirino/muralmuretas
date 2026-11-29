//! Uma mureta: retângulo translúcido com barra de título e uma grade de itens.
//! Título: arrastar move, duplo clique renomeia. Bordas e cantos redimensionam.
//! Botão direito abre o menu; "+" e "×" aparecem ao passar o mouse.
//! Itens: clique abre/executa; botão direito mostra as opções do item.

use std::path::PathBuf;

use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Align2, Area, Button, Color32, CornerRadius, CursorIcon, FontId, Id, Key,
    Layout, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::icons::IconCache;
use crate::item::{Item, Pick, Target};
use crate::launcher;

pub const MIN_SIZE: Vec2 = vec2(160.0, 90.0);
pub const DEFAULT_SIZE: Vec2 = vec2(320.0, 220.0);

const TITLE_H: f32 = 28.0;
const EDGE: f32 = 6.0; // espessura das bordas de redimensionamento
const CORNER: f32 = 14.0; // lado dos cantos de redimensionamento
const RADIUS: u8 = 6;
const BUTTONS_W: f32 = 60.0; // espaço dos botões "+" e "×" no título

// Grade de itens
const PAD: f32 = 8.0; // margem entre a borda da mureta e a grade
const CELL: Vec2 = vec2(80.0, 82.0); // espaço de cada item
const GAP: f32 = 4.0;
const ICON: f32 = 40.0; // lado do ícone, em pontos
const LABEL_SIZE: f32 = 12.0;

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

/// O que a mureta pede ao app depois de um frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Posição, tamanho, título ou itens mudaram: salvar.
    Changed,
    NewFence,
    Close,
    Quit,
    /// Abrir o seletor para adicionar itens nesta mureta.
    AddItems(Pick),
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
    /// Atalhos, pastas e arquivos, na ordem da grade.
    /// Fica por último para o TOML sair como `[[fences.items]]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,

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
            items: Vec::new(),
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

    /// Garante tamanho mínimo e a mureta inteira dentro de `bounds`.
    /// Retorna `true` se algo mudou.
    pub fn clamp_to(&mut self, bounds: Rect) -> bool {
        let old = self.rect();
        let size = old.size().max(MIN_SIZE).min(bounds.size());
        let min = old.min.max(bounds.min).min(bounds.max - size);
        self.set_rect(Rect::from_min_size(min, size));
        self.rect() != old
    }

    /// Adiciona caminhos, ignorando os que já estão na mureta.
    /// Retorna `true` se algum entrou.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> bool {
        let before = self.items.len();
        for path in paths {
            if !self.items.iter().any(|item| item.path == path) {
                self.items.push(Item::new(path));
            }
        }
        self.items.len() != before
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

    /// Desenha a mureta. `bounds` = área da janela em coordenadas absolutas.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        bounds: Rect,
        can_close: bool,
        icons: &mut IconCache,
    ) -> Action {
        let id = Id::new(("cerca", self.id));
        let local = self.rect().translate(-bounds.min.to_vec2());
        Area::new(id)
            .fixed_pos(local.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| self.ui(ui, id, bounds, can_close, icons))
            .inner
    }

    fn ui(
        &mut self,
        ui: &mut Ui,
        id: Id,
        bounds: Rect,
        can_close: bool,
        icons: &mut IconCache,
    ) -> Action {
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

        // 3) Itens (por cima do corpo, com rolagem se não couberem).
        if self.items_area(ui, id, items_rect(rect), icons) {
            action = Action::Changed;
        }

        // 4) Título: texto, campo de renomear ou confirmação de fechar.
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

        // 5) Botões que aparecem com o mouse por cima.
        if show_buttons {
            let close_rect = Rect::from_center_size(
                pos2(title_rect.right() - 24.0, title_rect.center().y),
                vec2(20.0, 20.0),
            );
            let new_rect = close_rect.translate(vec2(-22.0, 0.0));
            if title_button(ui, new_rect, id.with("btn_nova"), "+", "Nova mureta").clicked() {
                action = Action::NewFence;
            }
            if can_close
                && title_button(ui, close_rect, id.with("btn_fechar"), "×", "Fechar mureta")
                    .clicked()
            {
                self.ask_close();
            }
        }

        // 6) Menu do botão direito (no corpo vazio e no título).
        body.context_menu(|ui| self.menu(ui, can_close, &mut action));
        title.context_menu(|ui| self.menu(ui, can_close, &mut action));

        action
    }

    /// Área dos itens. Retorna `true` se algum item foi removido.
    fn items_area(&mut self, ui: &mut Ui, id: Id, area: Rect, icons: &mut IconCache) -> bool {
        if self.items.is_empty() {
            ui.painter_at(area).text(
                area.center(),
                Align2::CENTER_CENTER,
                "Botão direito → Adicionar",
                FontId::proportional(12.0),
                Color32::from_white_alpha(110),
            );
            return false;
        }

        let mut remove = None;
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical()
                .id_salt(id.with("itens"))
                .auto_shrink(false)
                // sem "arrastar para rolar": o arrasto fica livre para a Etapa 4
                .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                .show(ui, |ui| remove = self.grid(ui, id, icons));
        });

        match remove {
            Some(index) => {
                self.items.remove(index);
                true
            }
            None => false,
        }
    }

    /// Desenha a grade e trata os cliques. Retorna o índice a remover, se pedido.
    fn grid(&self, ui: &mut Ui, id: Id, icons: &mut IconCache) -> Option<usize> {
        let width = ui.available_width();
        let cols = (((width + GAP) / (CELL.x + GAP)).floor() as usize).max(1);
        let rows = self.items.len().div_ceil(cols);
        let height = rows as f32 * (CELL.y + GAP) - GAP;
        let (grid, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

        let ctx = ui.ctx().clone();
        let icon_px = (ICON * ctx.pixels_per_point()).round() as u32;
        let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let mut remove = None;

        for (index, item) in self.items.iter().enumerate() {
            let (row, col) = (index / cols, index % cols);
            let cell = Rect::from_min_size(
                grid.min + vec2(col as f32 * (CELL.x + GAP), row as f32 * (CELL.y + GAP)),
                CELL,
            );
            let resp = ui.interact(cell, id.with(("item", index)), Sense::click());
            let info = item.info();
            let broken = matches!(info.target, Target::Broken);
            let painter = ui.painter();

            // Destaque ao passar o mouse / pressionar.
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(cell, CornerRadius::same(5), Color32::from_white_alpha(50));
            } else if resp.hovered() {
                painter.rect_filled(cell, CornerRadius::same(5), Color32::from_white_alpha(28));
            }

            // Ícone, mantendo a proporção.
            let icon_center = pos2(cell.center().x, cell.top() + 6.0 + ICON / 2.0);
            let texture = icons
                .get(&ctx, &info.icon, icon_px)
                .or_else(|| icons.get(&ctx, info.fallback_icon, icon_px));
            if let Some((texture_id, size)) = texture {
                let draw = size * (ICON / size.max_elem());
                let tint = if broken { Color32::from_white_alpha(100) } else { Color32::WHITE };
                painter.image(texture_id, Rect::from_center_size(icon_center, draw), full_uv, tint);
            }

            // Nome: até 2 linhas, centralizado, com "…" se passar.
            let color = if broken { Color32::from_gray(150) } else { Color32::WHITE };
            let mut job = LayoutJob::simple(
                info.name.clone(),
                FontId::proportional(LABEL_SIZE),
                color,
                CELL.x - 6.0,
            );
            job.wrap.max_rows = 2;
            job.halign = Align::Center;
            let galley = painter.layout_job(job);
            painter.galley(pos2(cell.center().x, icon_center.y + ICON / 2.0 + 4.0), galley, color);

            // Clique abre. O 2º clique de um duplo clique é ignorado
            // (quem tem o hábito do duplo clique não abre o app duas vezes).
            if resp.clicked() && !resp.double_clicked() {
                if let Err(e) = launcher::activate(item) {
                    eprintln!("muralmuretas: não consegui abrir \"{}\": {e}", info.name);
                }
            }

            resp.context_menu(|ui| {
                if ui.add_enabled(!broken, Button::new("Abrir")).clicked() {
                    if let Err(e) = launcher::activate(item) {
                        eprintln!("muralmuretas: não consegui abrir \"{}\": {e}", info.name);
                    }
                    ui.close();
                }
                if ui.button("Abrir local do arquivo").clicked() {
                    if let Err(e) = launcher::open_location(item) {
                        eprintln!("muralmuretas: não consegui abrir a pasta: {e}");
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Remover da mureta").clicked() {
                    remove = Some(index);
                    ui.close();
                }
            });
            resp.on_hover_text(info.tooltip.as_str());
        }
        remove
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
        if ui.button("Adicionar atalho (.desktop)…").clicked() {
            *action = Action::AddItems(Pick::Apps);
            ui.close();
        }
        if ui.button("Adicionar pasta…").clicked() {
            *action = Action::AddItems(Pick::Folders);
            ui.close();
        }
        ui.separator();
        if ui.button("Renomear").clicked() {
            self.start_rename();
            ui.close();
        }
        if ui.button("Nova mureta").clicked() {
            *action = Action::NewFence;
            ui.close();
        }
        if ui
            .add_enabled(can_close, Button::new("Fechar mureta"))
            .on_disabled_hover_text("A última mureta não pode ser fechada")
            .clicked()
        {
            self.ask_close();
            ui.close();
        }
        ui.separator();
        if ui.button("Sair do Mural Muretas").clicked() {
            *action = Action::Quit;
            ui.close();
        }
    }
}

fn title_bar(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_H))
}

/// Área da grade: abaixo do título, com margem nas laterais e embaixo.
fn items_rect(rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top() + TITLE_H + 4.0),
        pos2(rect.right() - PAD, rect.bottom() - PAD),
    )
}

/// Faixa fina na borda (lados) ou quadrado no canto, sempre por dentro da mureta.
fn zone_rect(r: Rect, hx: i8, hy: i8) -> Rect {
    let size = if hx != 0 && hy != 0 { CORNER } else { EDGE };
    let xs = match hx {
        -1 => r.left()..=r.left() + size,
        1 => r.right() - size..=r.right(),
        _ => r.left()..=r.right(),
    };
    let ys = match hy {
        -1 => r.top()..=r.top() + size,
        1 => r.bottom() - size..=r.bottom(),
        _ => r.top()..=r.bottom(),
    };
    Rect::from_x_y_ranges(xs, ys)
}

fn resize_cursor(hx: i8, hy: i8) -> CursorIcon {
    match (hx, hy) {
        (-1, -1) | (1, 1) => CursorIcon::ResizeNwSe,
        (1, -1) | (-1, 1) => CursorIcon::ResizeNeSw,
        (_, 0) => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::ResizeVertical,
    }
}

/// Mover: mesmo tamanho, sem sair da tela.
fn moved(start: Rect, delta: Vec2, bounds: Rect) -> Rect {
    let size = start.size();
    let min = (start.min + delta).max(bounds.min).min(bounds.max - size);
    Rect::from_min_size(min, size)
}

/// Redimensionar pelo lado/canto (hx, hy), respeitando tamanho mínimo e a tela.
/// Usa max/min em vez de clamp para nunca entrar em pânico com limites invertidos.
fn resized(start: Rect, delta: Vec2, hx: i8, hy: i8, bounds: Rect) -> Rect {
    let mut r = start;
    if hx < 0 {
        r.min.x = (start.min.x + delta.x).min(start.max.x - MIN_SIZE.x).max(bounds.min.x);
    } else if hx > 0 {
        r.max.x = (start.max.x + delta.x).max(start.min.x + MIN_SIZE.x).min(bounds.max.x);
    }
    if hy < 0 {
        r.min.y = (start.min.y + delta.y).min(start.max.y - MIN_SIZE.y).max(bounds.min.y);
    } else if hy > 0 {
        r.max.y = (start.max.y + delta.y).max(start.min.y + MIN_SIZE.y).min(bounds.max.y);
    }
    r
}

/// Botão redondo do título ("+" e "×"), desenhado à mão.
fn title_button(ui: &Ui, rect: Rect, id: Id, text: &str, hint: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(40));
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(16.0),
        Color32::WHITE,
    );
    resp.on_hover_text(hint)
}

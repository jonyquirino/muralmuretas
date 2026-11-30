//! Uma mureta: retângulo translúcido com barra de título e uma grade de itens.
//! Título: arrastar move, duplo clique renomeia. Bordas e cantos redimensionam.
//! Botão direito abre o menu; "+" e "×" aparecem ao passar o mouse.
//! Itens: clique abre/executa; botão direito mostra as opções do item.
//! Janelas próprias: "Novo/Editar comando" e "Aparência / Cores".

use std::path::PathBuf;

use eframe::egui::color_picker::{Alpha, color_edit_button_srgba};
use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Align2, Area, Button, Color32, CornerRadius, CursorIcon, FontId, Grid, Id, Key,
    Layout, Order, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, TextStyle, Ui, UiBuilder, Vec2, Window, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::icons::IconCache;
use crate::item::{CustomCommand, Item, Pick, Target};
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

/// Destaque da mureta que vai receber os arquivos arrastados.
const DROP: Color32 = Color32::from_rgb(90, 170, 255);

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
    /// Posição, tamanho, título, cores ou itens mudaram: salvar.
    Changed,
    NewFence,
    Close,
    Quit,
    /// Abrir o seletor para adicionar itens nesta mureta.
    AddItems(Pick),
}

/// Pedido feito no menu de um item.
enum ItemRequest {
    Remove(usize),
    Edit(usize),
}

/// Comando em edição na janela "Novo/Editar comando".
#[derive(Default)]
struct CommandDraft {
    /// `Some(i)`: editando o item `i`. `None`: comando novo.
    editing: Option<usize>,
    command: CustomCommand,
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
    /// Cores em "#RRGGBBAA". Configs antigas, sem esses campos, usam o padrão.
    #[serde(default = "default_background", with = "hex_color")]
    pub background: Color32,
    #[serde(default = "default_border", with = "hex_color")]
    pub border: Color32,
    /// Atalhos, pastas, arquivos e comandos, na ordem da grade.
    /// Fica por último para o TOML sair como `[[fence.items]]`.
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
    /// Janela de comando aberta.
    #[serde(skip)]
    command_draft: Option<CommandDraft>,
    /// Janela de cores aberta.
    #[serde(skip)]
    appearance_open: bool,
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
            background: default_background(),
            border: default_border(),
            items: Vec::new(),
            drag_start: None,
            rename: None,
            confirm_close: false,
            command_draft: None,
            appearance_open: false,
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
            if !self.items.iter().any(|item| !item.is_command() && item.path == path) {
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
    /// `drop_hover`: há arquivos sendo arrastados sobre esta mureta.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        bounds: Rect,
        can_close: bool,
        drop_hover: bool,
        icons: &mut IconCache,
    ) -> Action {
        let id = Id::new(("cerca", self.id));
        let local = self.rect().translate(-bounds.min.to_vec2());
        Area::new(id)
            .fixed_pos(local.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| self.ui(ui, id, bounds, can_close, drop_hover, icons))
            .inner
    }

    fn ui(
        &mut self,
        ui: &mut Ui,
        id: Id,
        bounds: Rect,
        can_close: bool,
        drop_hover: bool,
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

        // 2) Fundo, já com a posição/tamanho deste frame e as cores da mureta.
        let rect = self.rect().translate(-offset);
        let title_rect = title_bar(rect);
        let hovered = ui.rect_contains_pointer(rect) || self.drag_start.is_some();
        let line = Stroke::new(1.0, if hovered { brighten(self.border) } else { self.border });
        let outline = if drop_hover { Stroke::new(2.0, DROP) } else { line };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(RADIUS),
            self.background,
            outline,
            StrokeKind::Inside,
        );
        painter.rect_filled(
            title_rect,
            CornerRadius { nw: RADIUS, ne: RADIUS, sw: 0, se: 0 },
            Color32::from_black_alpha(70),
        );
        painter.hline(rect.x_range(), title_rect.bottom(), line);

        // 3) Itens (por cima do corpo, com rolagem se não couberem).
        if self.items_area(ui, id, items_rect(rect), icons) {
            action = Action::Changed;
        }
        if drop_hover {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS), DROP.gamma_multiply(0.15));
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

        // 7) Janelas de comando e de cores (ao lado da mureta).
        let anchor = rect.right_top() + vec2(8.0, 0.0);
        if self.command_window(ui.ctx(), id, anchor) && action == Action::None {
            action = Action::Changed;
        }
        if self.appearance_window(ui.ctx(), id, anchor) && action == Action::None {
            action = Action::Changed;
        }

        action
    }

    /// Começa/continua/termina um arrasto. `apply(início, deslocamento)` dá o
    /// novo retângulo. Retorna `true` ao soltar (hora de salvar).
    fn drag(&mut self, resp: &Response, apply: impl Fn(Rect, Vec2) -> Rect) -> bool {
        if resp.drag_started() {
            self.drag_start = Some(self.rect());
        }
        let Some(start) = self.drag_start else { return false };
        if resp.dragged() {
            let origin = resp.ctx.input(|i| i.pointer.press_origin());
            if let (Some(origin), Some(pos)) = (origin, resp.interact_pointer_pos()) {
                self.set_rect(apply(start, pos - origin));
            }
        }
        if resp.drag_stopped() {
            self.drag_start = None;
            return true;
        }
        false
    }

    fn menu(&mut self, ui: &mut Ui, can_close: bool, action: &mut Action) {
        if ui.button("Adicionar atalhos…").clicked() {
            *action = Action::AddItems(Pick::Apps);
            ui.close();
        }
        if ui.button("Adicionar pastas…").clicked() {
            *action = Action::AddItems(Pick::Folders);
            ui.close();
        }
        if ui.button("Adicionar comando…").clicked() {
            self.command_draft = Some(CommandDraft::default());
            ui.close();
        }
        ui.separator();
        if ui.button("Renomear").clicked() {
            self.start_rename();
            ui.close();
        }
        if ui.button("Aparência / Cores…").clicked() {
            self.appearance_open = true;
            ui.close();
        }
        if ui.button("Nova mureta").clicked() {
            *action = Action::NewFence;
            ui.close();
        }
        if ui.add_enabled(can_close, Button::new("Fechar mureta")).clicked() {
            self.ask_close();
            ui.close();
        }
        ui.separator();
        let mut autostart = config::autostart_enabled();
        if ui.checkbox(&mut autostart, "Iniciar com o Linux Mint").changed() {
            if let Err(e) = config::set_autostart(autostart) {
                eprintln!("muralmuretas: não consegui alterar o início automático: {e}");
            }
            ui.close();
        }
        ui.separator();
        if ui.button("Sair do Mural Muretas").clicked() {
            *action = Action::Quit;
            ui.close();
        }
    }

    /// Campo de renomear no título. Enter ou clicar fora confirma; Esc cancela.
    fn rename_ui(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let Some(text) = self.rename.as_mut() else { return false };
        let edit = TextEdit::singleline(text).font(FontId::proportional(14.0));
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

    /// "Fechar esta mureta? Sim / Não" no lugar do título.
    fn confirm_ui(&mut self, ui: &mut Ui, rect: Rect) -> Option<Action> {
        let mut result = None;
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(
            UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 3.0))).layout(layout),
            |ui| {
                ui.label(RichText::new("Fechar esta mureta?").color(Color32::WHITE));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Não").clicked() {
                        self.confirm_close = false;
                    }
                    if ui.small_button("Sim").clicked() {
                        result = Some(Action::Close);
                    }
                });
            },
        );
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_close = false;
        }
        result
    }

    /// Janela "Novo/Editar comando". Retorna `true` se um item foi criado/alterado.
    fn command_window(&mut self, ctx: &egui::Context, id: Id, anchor: Pos2) -> bool {
        let Some(draft) = &mut self.command_draft else { return false };
        let editing = draft.editing.is_some();
        let mut open = true;
        let (mut save, mut cancel) = (false, false);

        Window::new(if editing { "Editar comando" } else { "Novo comando" })
            .id(id.with("janela_comando"))
            .order(Order::Foreground)
            .default_pos(anchor)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let c = &mut draft.command;
                Grid::new(id.with("campos_comando"))
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Nome:");
                        ui.add(
                            TextEdit::singleline(&mut c.name)
                                .hint_text("Ex.: Atualizar sistema")
                                .desired_width(280.0),
                        );
                        ui.end_row();

                        ui.label("Comando:");
                        ui.add(
                            TextEdit::multiline(&mut c.command)
                                .font(TextStyle::Monospace)
                                .hint_text("Ex.: sudo apt update && sudo apt upgrade")
                                .desired_rows(3)
                                .desired_width(280.0),
                        );
                        ui.end_row();

                        ui.label("Ícone:");
                        ui.add(
                            TextEdit::singleline(&mut c.icon)
                                .hint_text("Opcional: nome no tema ou caminho")
                                .desired_width(280.0),
                        );
                        ui.end_row();

                        ui.label("");
                        ui.checkbox(&mut c.terminal, "Abrir no terminal");
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let valid = !c.name.trim().is_empty() && !c.command.trim().is_empty();
                    let label = if editing { "Salvar" } else { "Adicionar" };
                    if ui.add_enabled(valid, Button::new(label)).clicked() {
                        save = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
            });

        if save {
            let Some(draft) = self.command_draft.take() else { return false };
            let mut c = draft.command;
            c.name = c.name.trim().to_owned();
            c.command = c.command.trim().to_owned();
            c.icon = c.icon.trim().to_owned();
            match draft
                .editing
                .and_then(|i| self.items.get_mut(i))
                .filter(|item| item.is_command())
            {
                Some(item) => item.set_command(c),
                None => self.items.push(Item::from_command(c)),
            }
            return true;
        }
        if cancel || !open {
            self.command_draft = None;
        }
        false
    }

    /// Janela "Aparência / Cores". As cores mudam ao vivo; retorna `true` ao
    /// fechar a janela (salva uma vez, não a cada movimento do seletor).
    fn appearance_window(&mut self, ctx: &egui::Context, id: Id, anchor: Pos2) -> bool {
        if !self.appearance_open {
            return false;
        }
        let mut open = true;
        let mut done = false;

        Window::new("Aparência / Cores")
            .id(id.with("janela_cores"))
            .order(Order::Foreground)
            .default_pos(anchor)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(RichText::new(&self.title).strong());
                ui.add_space(4.0);
                Grid::new(id.with("campos_cores"))
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Fundo:");
                        color_edit_button_srgba(ui, &mut self.background, Alpha::OnlyBlend);
                        ui.end_row();
                        ui.label("Borda:");
                        color_edit_button_srgba(ui, &mut self.border, Alpha::OnlyBlend);
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Restaurar padrão").clicked() {
                        self.background = default_background();
                        self.border = default_border();
                    }
                    if ui.button("Fechar").clicked() {
                        done = true;
                    }
                });
            });

        if done || !open {
            self.appearance_open = false;
            return true;
        }
        false
    }

    /// Área dos itens. Retorna `true` se algum item foi removido.
    fn items_area(&mut self, ui: &mut Ui, id: Id, area: Rect, icons: &mut IconCache) -> bool {
        if self.items.is_empty() {
            ui.painter_at(area).text(
                area.center(),
                Align2::CENTER_CENTER,
                "Arraste arquivos para cá\nou botão direito → Adicionar",
                FontId::proportional(12.0),
                Color32::from_white_alpha(110),
            );
            return false;
        }

        let mut request = None;
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical()
                .id_salt(id.with("itens"))
                .auto_shrink(false)
                // sem "arrastar para rolar": o arrasto fica para mover/redimensionar
                .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                .show(ui, |ui| request = self.grid(ui, id, icons));
        });

        match request {
            Some(ItemRequest::Remove(index)) if index < self.items.len() => {
                self.items.remove(index);
                // mantém a janela de edição apontando para o item certo
                if let Some(draft) = &mut self.command_draft {
                    draft.editing = match draft.editing {
                        Some(e) if e == index => None,
                        Some(e) if e > index => Some(e - 1),
                        other => other,
                    };
                }
                true
            }
            Some(ItemRequest::Edit(index)) => {
                if let Some(command) = self.items.get(index).and_then(Item::custom) {
                    self.command_draft = Some(CommandDraft {
                        editing: Some(index),
                        command,
                    });
                }
                false
            }
            _ => false,
        }
    }

    /// Desenha a grade e trata os cliques. Retorna o pedido feito no menu de um item.
    fn grid(&self, ui: &mut Ui, id: Id, icons: &mut IconCache) -> Option<ItemRequest> {
        let width = ui.available_width();
        let cols = (((width + GAP) / (CELL.x + GAP)).floor() as usize).max(1);
        let rows = self.items.len().div_ceil(cols);
        let height = rows as f32 * (CELL.y + GAP) - GAP;
        let (grid, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

        let ctx = ui.ctx().clone();
        let icon_px = (ICON * ctx.pixels_per_point()).round() as u32;
        let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let mut request = None;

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
                if item.is_command() {
                    if ui.button("Editar comando…").clicked() {
                        request = Some(ItemRequest::Edit(index));
                        ui.close();
                    }
                } else if ui.button("Abrir local do arquivo").clicked() {
                    if let Err(e) = launcher::open_location(item) {
                        eprintln!("muralmuretas: não consegui abrir a pasta: {e}");
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Remover da mureta").clicked() {
                    request = Some(ItemRequest::Remove(index));
                    ui.close();
                }
            });
            resp.on_hover_text(info.tooltip.as_str());
        }

        request
    }
}

fn title_button(ui: &mut Ui, rect: Rect, id: Id, text: &str, tip: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(4), Color32::from_white_alpha(40));
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(16.0),
        Color32::WHITE,
    );
    resp.on_hover_text(tip)
}

fn title_bar(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_H))
}

fn items_rect(rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top() + TITLE_H + PAD / 2.0),
        pos2(rect.right() - PAD, rect.bottom() - PAD),
    )
}

/// Faixa de redimensionamento: bordas finas entre os cantos, cantos quadrados.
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
        (_, 0) => CursorIcon::ResizeHorizontal,
        (0, _) => CursorIcon::ResizeVertical,
        (-1, -1) | (1, 1) => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

/// Move sem sair da tela.
fn moved(start: Rect, delta: Vec2, bounds: Rect) -> Rect {
    let r = start.translate(delta);
    let min = r.min.max(bounds.min).min(bounds.max - r.size());
    Rect::from_min_size(min, r.size())
}

/// Redimensiona pela borda (hx, hy), respeitando o tamanho mínimo e a tela.
fn resized(start: Rect, delta: Vec2, hx: i8, hy: i8, bounds: Rect) -> Rect {
    let mut r = start;
    match hx {
        -1 => r.min.x = (start.min.x + delta.x).max(bounds.min.x).min(start.max.x - MIN_SIZE.x),
        1 => r.max.x = (start.max.x + delta.x).min(bounds.max.x).max(start.min.x + MIN_SIZE.x),
        _ => {}
    }
    match hy {
        -1 => r.min.y = (start.min.y + delta.y).max(bounds.min.y).min(start.max.y - MIN_SIZE.y),
        1 => r.max.y = (start.max.y + delta.y).min(bounds.max.y).max(start.min.y + MIN_SIZE.y),
        _ => {}
    }
    r
}

fn default_background() -> Color32 {
    Color32::from_black_alpha(110)
}

fn default_border() -> Color32 {
    Color32::from_white_alpha(40)
}

/// Borda com o mouse por cima: mesma cor, mais opaca (40 → 90 no padrão).
fn brighten(c: Color32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let a = (u16::from(a) * 9 / 4).min(255) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// `Color32` <-> "#RRGGBBAA" (sem pré-multiplicar, fácil de editar à mão).
/// Também aceita "#RRGGBB" (opaco).
mod hex_color {
    use eframe::egui::Color32;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(color: &Color32, s: S) -> Result<S::Ok, S::Error> {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}{a:02x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color32, D::Error> {
        let text = String::deserialize(d)?;
        parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "cor inválida \"{text}\" (use #RRGGBB ou #RRGGBBAA)"
            ))
        })
    }

    fn parse(text: &str) -> Option<Color32> {
        let hex = text.trim().strip_prefix('#')?;
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        let (r, g, b) = (byte(0)?, byte(2)?, byte(4)?);
        let a = match hex.len() {
            6 => 255,
            8 => byte(6)?,
            _ => return None,
        };
        Some(Color32::from_rgba_unmultiplied(r, g, b, a))
    }
}

//! Uma mureta: retângulo translúcido com barra de título e itens, numa grade
//! simples ou dividida em seções (colunas estilo Kanban).
//! Título: arrastar move, duplo clique renomeia. Bordas e cantos redimensionam.
//! Botão direito abre o menu; "+" e "×" aparecem ao passar o mouse.
//! Itens: clique abre/executa; arrastar move (entre seções e entre muretas);
//! botão direito mostra as opções. Notas: duplo clique edita.
//! Janelas próprias: "Novo/Editar comando", "Nova/Editar nota" e "Aparência / Cores".

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::color_picker::{Alpha, color_edit_button_srgba};
use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::text::{Galley, LayoutJob};
use eframe::egui::{
    self, Align, Align2, Area, Button, Color32, CornerRadius, CursorIcon, FontId, Grid, Id, Key,
    Layout, Order, Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, TextStyle, Ui, UiBuilder, Vec2, Window, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::icons::IconCache;
use crate::item::{CustomCommand, Item, Note, Pick, Target};
use crate::launcher;

pub const MIN_SIZE: Vec2 = vec2(160.0, 90.0);
pub const DEFAULT_SIZE: Vec2 = vec2(320.0, 220.0);

/// Cor de destaque da identidade visual (#ffb3ae).
pub const ACCENT: Color32 = Color32::from_rgb(255, 179, 174);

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

// Seções e notas
const SECTION_H: f32 = 22.0; // cabeçalho de cada seção
const SECTION_GAP: f32 = 6.0; // espaço entre colunas
const NOTE_PAD: f32 = 6.0;
const NOTE_SIZE: f32 = 13.0;
const NOTE_MIN_H: f32 = 28.0;
const NOTE_MAX_ROWS: usize = 14;
const NOTE_EDIT_W: f32 = 300.0;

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
    /// Posição, tamanho, título, cores, seções ou itens mudaram: salvar.
    Changed,
    NewFence,
    Close,
    Quit,
    /// Abrir o seletor para adicionar itens nesta mureta.
    AddItems(Pick),
    /// Começou a arrastar o item com este `uid`.
    StartDrag(u64),
    /// O item arrastado foi solto aqui: seção e posição de inserção.
    DropItem { section: usize, index: usize },
    /// Easter Egg: mureta com data/hora e uma frase sorteada.
    SecretFence,
}

/// Pedido feito no menu (ou com o mouse) sobre um item.
enum ItemRequest {
    Remove(u64),
    EditCommand(u64),
    EditNote(u64),
    StartDrag(u64),
}

/// Pedido feito no cabeçalho de uma seção.
enum SectionRequest {
    Rename(usize),
    AddNote(usize),
    MoveLeft(usize),
    MoveRight(usize),
    Remove(usize),
    /// Renomeação confirmada (salvar).
    Renamed,
}

/// Comando em edição na janela "Novo/Editar comando".
#[derive(Default)]
struct CommandDraft {
    /// `Some(uid)`: editando esse item. `None`: comando novo.
    editing: Option<u64>,
    /// Seção que recebe o comando novo.
    section: usize,
    command: CustomCommand,
}

/// Nota em edição na janela "Nova/Editar nota".
#[derive(Default)]
struct NoteDraft {
    editing: Option<u64>,
    section: usize,
    note: Note,
}

/// Coluna interna da mureta, com título próprio.
#[derive(Default, Serialize, Deserialize)]
pub struct Section {
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

/// Resultado do desenho de uma lista de itens.
struct ListOutput {
    request: Option<ItemRequest>,
    /// Retângulo de cada item (coordenadas da janela) e se é nota.
    cells: Vec<(Rect, bool)>,
    /// Parte visível da lista (dentro da rolagem).
    clip: Rect,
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
    #[serde(default = "default_background", with = "crate::config::hex_color")]
    pub background: Color32,
    #[serde(default = "default_border", with = "crate::config::hex_color")]
    pub border: Color32,
    /// Itens da grade simples (mureta sem seções), na ordem da grade.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
    /// Seções internas (Kanban). Vazio = grade simples com `items`.
    /// No TOML: `[[fence.section]]` com `[[fence.section.items]]`.
    #[serde(default, rename = "section", skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,

    /// Retângulo no início do arrasto/redimensionamento atual.
    #[serde(skip)]
    drag_start: Option<Rect>,
    /// Texto em edição enquanto renomeia.
    #[serde(skip)]
    rename: Option<String>,
    /// Seção sendo renomeada e o texto em edição.
    #[serde(skip)]
    section_rename: Option<(usize, String)>,
    /// Mostrando "Fechar? Sim/Não" no título.
    #[serde(skip)]
    confirm_close: bool,
    /// Janela de comando aberta.
    #[serde(skip)]
    command_draft: Option<CommandDraft>,
    /// Janela de nota aberta.
    #[serde(skip)]
    note_draft: Option<NoteDraft>,
    /// Janela de cores aberta.
    #[serde(skip)]
    appearance_open: bool,
    /// Seção que recebe os itens de "Adicionar…" (a última clicada com o botão direito).
    #[serde(skip)]
    target_section: usize,
    /// Colunas do último frame, em coordenadas absolutas (para saber onde soltar).
    #[serde(skip)]
    section_rects: Vec<Rect>,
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
            sections: Vec::new(),
            drag_start: None,
            rename: None,
            section_rename: None,
            confirm_close: false,
            command_draft: None,
            note_draft: None,
            appearance_open: false,
            target_section: 0,
            section_rects: Vec::new(),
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

    // -----------------------------------------------------------------------
    // Listas de itens (grade simples ou seções)
    // -----------------------------------------------------------------------

    fn section_count(&self) -> usize {
        self.sections.len().max(1)
    }

    fn list(&self, section: usize) -> &[Item] {
        if self.sections.is_empty() {
            &self.items
        } else {
            self.sections.get(section).map_or(&[][..], |s| s.items.as_slice())
        }
    }

    /// Lista da seção (índice fora do intervalo vai para a última).
    fn list_mut(&mut self, section: usize) -> &mut Vec<Item> {
        if self.sections.is_empty() {
            &mut self.items
        } else {
            let last = self.sections.len() - 1;
            &mut self.sections[section.min(last)].items
        }
    }

    fn all_items(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .chain(self.sections.iter().flat_map(|s| s.items.iter()))
    }

    /// (seção, posição) do item com esse `uid`.
    pub fn find(&self, uid: u64) -> Option<(usize, usize)> {
        (0..self.section_count()).find_map(|s| {
            self.list(s)
                .iter()
                .position(|item| item.uid() == uid)
                .map(|i| (s, i))
        })
    }

    fn find_item(&self, uid: u64) -> Option<&Item> {
        self.all_items().find(|item| item.uid() == uid)
    }

    fn item_mut(&mut self, uid: u64) -> Option<&mut Item> {
        let (s, i) = self.find(uid)?;
        self.list_mut(s).get_mut(i)
    }

    /// Tira o item da mureta (para remover ou mover).
    pub fn take_item(&mut self, uid: u64) -> Option<Item> {
        let (s, i) = self.find(uid)?;
        Some(self.list_mut(s).remove(i))
    }

    /// Insere na seção, na posição dada (limitada ao tamanho da lista).
    pub fn insert_item(&mut self, section: usize, index: usize, item: Item) {
        let list = self.list_mut(section);
        let index = index.min(list.len());
        list.insert(index, item);
    }

    /// Texto curto para mostrar junto ao ponteiro enquanto o item é arrastado.
    pub fn item_label(&self, uid: u64) -> Option<String> {
        let item = self.find_item(uid)?;
        Some(match &item.note {
            Some(note) => short(&note.text, 40),
            None => short(&item.info().name, 40),
        })
    }

    /// Seção sob a posição (coordenadas absolutas), pelo último frame desenhado.
    fn section_at(&self, pos: Pos2) -> Option<usize> {
        self.section_rects.iter().position(|r| r.contains(pos))
    }

    /// Adiciona caminhos, ignorando os que já estão na mureta. `at` (absoluto)
    /// escolhe a seção; sem ele, vai para a última seção clicada.
    /// Retorna `true` se algum entrou.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, at: Option<Pos2>) -> bool {
        let section = at
            .and_then(|p| self.section_at(p))
            .unwrap_or(self.target_section);
        let mut added = false;
        for path in paths {
            let exists = self
                .all_items()
                .any(|item| !item.is_command() && !item.is_note() && item.path == path);
            if !exists {
                self.list_mut(section).push(Item::new(path));
                added = true;
            }
        }
        added
    }

    fn split_into_sections(&mut self) {
        if !self.sections.is_empty() {
            return;
        }
        let items = std::mem::take(&mut self.items);
        self.sections.push(Section { title: "Seção 1".into(), items });
        self.sections.push(Section { title: "Seção 2".into(), items: Vec::new() });
    }

    fn push_section(&mut self) {
        if self.sections.is_empty() {
            self.split_into_sections();
            return;
        }
        let title = format!("Seção {}", self.sections.len() + 1);
        self.sections.push(Section { title, items: Vec::new() });
    }

    /// Volta a ser grade simples, com todos os itens na ordem das colunas.
    fn merge_sections(&mut self) {
        self.section_rename = None;
        for section in std::mem::take(&mut self.sections) {
            self.items.extend(section.items);
        }
    }

    /// Remove a seção; os itens dela vão para a vizinha da esquerda (ou a
    /// primeira). Sobrando uma só, volta a ser grade simples.
    fn remove_section(&mut self, s: usize) -> bool {
        if s >= self.sections.len() {
            return false;
        }
        self.section_rename = None;
        let removed = self.sections.remove(s);
        if self.sections.is_empty() {
            self.items.extend(removed.items);
            return true;
        }
        let to = s.saturating_sub(1);
        self.sections[to].items.extend(removed.items);
        if self.sections.len() == 1 {
            self.merge_sections();
        }
        true
    }

    // -----------------------------------------------------------------------
    // Renomear e fechar
    // -----------------------------------------------------------------------

    /// Aplica renomeações pendentes (título e seção). Retorna `true` se algo mudou.
    pub fn commit_rename(&mut self) -> bool {
        let title = self.commit_title_rename();
        let section = self.commit_section_rename();
        title || section
    }

    fn commit_title_rename(&mut self) -> bool {
        let Some(text) = self.rename.take() else { return false };
        let text = text.trim();
        if text.is_empty() || text == self.title {
            return false;
        }
        self.title = text.to_owned();
        true
    }

    fn commit_section_rename(&mut self) -> bool {
        let Some((s, text)) = self.section_rename.take() else { return false };
        let text = text.trim().to_owned();
        match self.sections.get_mut(s) {
            Some(section) if section.title != text => {
                section.title = text;
                true
            }
            _ => false,
        }
    }

    fn start_rename(&mut self) {
        self.confirm_close = false;
        self.section_rename = None;
        self.rename = Some(self.title.clone());
    }

    fn ask_close(&mut self) {
        self.rename = None;
        self.confirm_close = true;
    }

    // -----------------------------------------------------------------------
    // Desenho
    // -----------------------------------------------------------------------

    /// Desenha a mureta. `bounds` = área da janela em coordenadas absolutas.
    /// `drop_hover`: há arquivos do Nemo sendo arrastados sobre esta mureta.
    /// `dragging`: `uid` do item sendo arrastado (de qualquer mureta).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        bounds: Rect,
        can_close: bool,
        drop_hover: bool,
        dragging: Option<u64>,
        icons: &mut IconCache,
    ) -> Action {
        let id = Id::new(("cerca", self.id));
        let local = self.rect().translate(-bounds.min.to_vec2());
        Area::new(id)
            .fixed_pos(local.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                self.ui(ui, id, bounds, can_close, drop_hover, dragging, icons)
            })
            .inner
    }

    #[allow(clippy::too_many_arguments)]
    fn ui(
        &mut self,
        ui: &mut Ui,
        id: Id,
        bounds: Rect,
        can_close: bool,
        drop_hover: bool,
        dragging: Option<u64>,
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
        // Botão direito no corpo: "Adicionar…" vai para a seção clicada.
        if body.secondary_clicked() {
            if let Some(p) = ui.ctx().pointer_interact_pos() {
                self.target_section = self.section_at(p + offset).unwrap_or(0);
            }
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
        let outline = if drop_hover { Stroke::new(2.0, ACCENT) } else { line };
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

        // 3) Itens / seções (por cima do corpo, com rolagem se não couberem).
        let content = self.content(ui, id, items_rect(rect), offset, dragging, icons);
        if content != Action::None {
            action = content;
        }
        if drop_hover {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS), ACCENT.gamma_multiply(0.15));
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

        // 7) Janelas de comando, nota e cores (ao lado da mureta).
        let anchor = rect.right_top() + vec2(8.0, 0.0);
        if self.command_window(ui.ctx(), id, anchor) && action == Action::None {
            action = Action::Changed;
        }
        if self.note_window(ui.ctx(), id, anchor) && action == Action::None {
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
            self.command_draft = Some(CommandDraft {
                section: self.target_section,
                ..Default::default()
            });
            ui.close();
        }
        if ui.button("Adicionar nota…").clicked() {
            self.note_draft = Some(NoteDraft {
                section: self.target_section,
                ..Default::default()
            });
            ui.close();
        }
        ui.separator();
        if self.sections.is_empty() {
            if ui.button("Dividir em seções").clicked() {
                self.split_into_sections();
                *action = Action::Changed;
                ui.close();
            }
        } else {
            if ui.button("Adicionar seção").clicked() {
                self.push_section();
                *action = Action::Changed;
                ui.close();
            }
            if ui.button("Juntar seções (grade simples)").clicked() {
                self.merge_sections();
                *action = Action::Changed;
                ui.close();
            }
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
        if ui.button("Super Secret Settings").clicked() {
            *action = Action::SecretFence;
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
            return self.commit_title_rename();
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

    // -----------------------------------------------------------------------
    // Conteúdo: colunas, listas e arrastar/soltar
    // -----------------------------------------------------------------------

    /// Desenha as colunas (ou a grade simples) e trata arrastar/soltar.
    fn content(
        &mut self,
        ui: &mut Ui,
        id: Id,
        area: Rect,
        offset: Vec2,
        dragging: Option<u64>,
        icons: &mut IconCache,
    ) -> Action {
        let sectioned = !self.sections.is_empty();
        let n = self.section_count();
        let col_w = ((area.width() - SECTION_GAP * (n - 1) as f32) / n as f32).max(1.0);

        // (coluna, parte visível da lista, células) em coordenadas da janela
        let mut columns = Vec::with_capacity(n);
        let mut item_request = None;
        let mut section_request = None;

        for s in 0..n {
            let col = Rect::from_min_size(
                pos2(area.left() + s as f32 * (col_w + SECTION_GAP), area.top()),
                vec2(col_w, area.height()),
            );
            let list_rect = if sectioned {
                ui.painter()
                    .rect_filled(col, CornerRadius::same(4), Color32::from_white_alpha(10));
                let header = Rect::from_min_size(col.min, vec2(col.width(), SECTION_H));
                if let Some(r) = self.section_header(ui, id, s, header) {
                    section_request = Some(r);
                }
                Rect::from_min_max(
                    pos2(col.left() + 4.0, header.bottom() + 4.0),
                    pos2(col.right() - 4.0, col.bottom() - 4.0),
                )
            } else {
                col
            };
            let out = self.list_ui(ui, id, s, list_rect, dragging, icons);
            if out.request.is_some() {
                item_request = out.request;
            }
            columns.push((col, list_rect.intersect(out.clip), out.cells));
        }
        self.section_rects = columns.iter().map(|(col, _, _)| col.translate(offset)).collect();

        let mut action = Action::None;
        if let Some(req) = item_request {
            action = self.apply_item_request(req);
        }
        if let Some(req) = section_request {
            if self.apply_section_request(req) && action == Action::None {
                action = Action::Changed;
            }
        }

        // Item sendo arrastado (desta ou de outra mureta): onde ele cairia?
        if dragging.is_some() {
            let fence_rect = self.rect().translate(-offset);
            let pointer = ui.ctx().input(|i| i.pointer.latest_pos());
            if let Some(p) = pointer.filter(|p| fence_rect.contains(*p)) {
                let s = columns
                    .iter()
                    .position(|(col, _, _)| p.x <= col.right())
                    .unwrap_or(columns.len() - 1);
                let (col, visible, cells) = &columns[s];
                ui.painter().rect_stroke(
                    *col,
                    CornerRadius::same(4),
                    Stroke::new(1.5, ACCENT),
                    StrokeKind::Inside,
                );
                let index = insertion_index(cells, p);
                paint_drop_marker(&ui.painter_at(*visible), cells, index);
                if ui.ctx().input(|i| i.pointer.any_released()) {
                    action = Action::DropItem { section: s, index };
                }
            }
        }

        action
    }

    /// Cabeçalho de uma seção: título, contagem, renomear e menu.
    fn section_header(&mut self, ui: &mut Ui, id: Id, s: usize, rect: Rect) -> Option<SectionRequest> {
        let n = self.sections.len();
        let resp = ui.interact(rect, id.with(("secao", s)), Sense::click());
        ui.painter().rect_filled(
            rect,
            CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 },
            Color32::from_black_alpha(60),
        );
        if resp.secondary_clicked() {
            self.target_section = s;
        }

        let mut request = None;
        if let Some((_, text)) = self.section_rename.as_mut().filter(|(i, _)| *i == s) {
            let edit = TextEdit::singleline(text).font(FontId::proportional(12.0));
            let r = ui.put(rect.shrink2(vec2(4.0, 2.0)), edit);
            if r.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.section_rename = None;
                } else if self.commit_section_rename() {
                    request = Some(SectionRequest::Renamed);
                }
            } else if !r.has_focus() {
                r.request_focus();
            }
        } else {
            let painter = ui.painter_at(rect.shrink2(vec2(6.0, 0.0)));
            let title = self.sections.get(s).map_or("", |sec| sec.title.as_str());
            let (text, color) = if title.trim().is_empty() {
                ("Sem título", Color32::from_white_alpha(120))
            } else {
                (title, Color32::from_white_alpha(230))
            };
            painter.text(
                pos2(rect.left() + 6.0, rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.0),
                color,
            );
            painter.text(
                pos2(rect.right() - 6.0, rect.center().y),
                Align2::RIGHT_CENTER,
                self.list(s).len().to_string(),
                FontId::proportional(11.0),
                Color32::from_white_alpha(110),
            );
            if resp.double_clicked() {
                request = Some(SectionRequest::Rename(s));
            }
        }

        resp.context_menu(|ui| {
            if ui.button("Renomear seção").clicked() {
                request = Some(SectionRequest::Rename(s));
                ui.close();
            }
            if ui.button("Adicionar nota aqui…").clicked() {
                request = Some(SectionRequest::AddNote(s));
                ui.close();
            }
            ui.separator();
            if ui.add_enabled(s > 0, Button::new("Mover para a esquerda")).clicked() {
                request = Some(SectionRequest::MoveLeft(s));
                ui.close();
            }
            if ui.add_enabled(s + 1 < n, Button::new("Mover para a direita")).clicked() {
                request = Some(SectionRequest::MoveRight(s));
                ui.close();
            }
            ui.separator();
            if ui
                .button("Remover seção")
                .on_hover_text("Os itens vão para a seção vizinha")
                .clicked()
            {
                request = Some(SectionRequest::Remove(s));
                ui.close();
            }
        });
        request
    }

    /// Retorna `true` se a estrutura mudou (salvar).
    fn apply_section_request(&mut self, req: SectionRequest) -> bool {
        let len = self.sections.len();
        match req {
            SectionRequest::Rename(s) => {
                if let Some(section) = self.sections.get(s) {
                    let title = section.title.clone();
                    self.rename = None;
                    self.section_rename = Some((s, title));
                }
                false
            }
            SectionRequest::AddNote(s) => {
                self.note_draft = Some(NoteDraft { section: s, ..Default::default() });
                false
            }
            SectionRequest::MoveLeft(s) if s > 0 && s < len => {
                self.section_rename = None;
                self.sections.swap(s, s - 1);
                true
            }
            SectionRequest::MoveRight(s) if s + 1 < len => {
                self.section_rename = None;
                self.sections.swap(s, s + 1);
                true
            }
            SectionRequest::Remove(s) => self.remove_section(s),
            SectionRequest::Renamed => true,
            _ => false,
        }
    }

    fn apply_item_request(&mut self, req: ItemRequest) -> Action {
        match req {
            ItemRequest::StartDrag(uid) => Action::StartDrag(uid),
            ItemRequest::Remove(uid) => {
                if self.command_draft.as_ref().is_some_and(|d| d.editing == Some(uid)) {
                    self.command_draft = None;
                }
                if self.note_draft.as_ref().is_some_and(|d| d.editing == Some(uid)) {
                    self.note_draft = None;
                }
                if self.take_item(uid).is_some() { Action::Changed } else { Action::None }
            }
            ItemRequest::EditCommand(uid) => {
                let (section, _) = self.find(uid).unwrap_or_default();
                if let Some(command) = self.find_item(uid).and_then(Item::custom) {
                    self.command_draft = Some(CommandDraft {
                        editing: Some(uid),
                        section,
                        command,
                    });
                }
                Action::None
            }
            ItemRequest::EditNote(uid) => {
                let (section, _) = self.find(uid).unwrap_or_default();
                if let Some(note) = self.find_item(uid).and_then(|item| item.note.clone()) {
                    self.note_draft = Some(NoteDraft {
                        editing: Some(uid),
                        section,
                        note,
                    });
                }
                Action::None
            }
        }
    }

    /// Uma lista (grade simples ou coluna), com rolagem própria.
    fn list_ui(
        &self,
        ui: &mut Ui,
        id: Id,
        s: usize,
        area: Rect,
        dragging: Option<u64>,
        icons: &mut IconCache,
    ) -> ListOutput {
        let items = self.list(s);
        let mut out = ListOutput {
            request: None,
            cells: Vec::new(),
            clip: area,
        };
        if items.is_empty() {
            let text = if self.sections.is_empty() {
                "Arraste arquivos para cá\nou botão direito → Adicionar"
            } else {
                "Vazio\n(arraste itens para cá)"
            };
            ui.painter_at(area).text(
                area.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(12.0),
                Color32::from_white_alpha(110),
            );
            return out;
        }

        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical()
                .id_salt(id.with(("itens", s)))
                .auto_shrink(false)
                // sem "arrastar para rolar": o arrasto fica para mover itens/muretas
                .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                .show(ui, |ui| {
                    out.clip = ui.clip_rect();
                    paint_list(ui, id, items, dragging, icons, &mut out);
                });
        });
        out
    }

    // -----------------------------------------------------------------------
    // Janelas
    // -----------------------------------------------------------------------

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
            match draft.editing {
                // Se o item foi removido enquanto a janela estava aberta, não recria.
                Some(uid) => {
                    if let Some(item) = self.item_mut(uid).filter(|item| item.is_command()) {
                        item.set_command(c);
                    }
                }
                None => self.list_mut(draft.section).push(Item::from_command(c)),
            }
            return true;
        }
        if cancel || !open {
            self.command_draft = None;
        }
        false
    }

    /// Janela "Nova/Editar nota". Retorna `true` se um item foi criado/alterado.
    fn note_window(&mut self, ctx: &egui::Context, id: Id, anchor: Pos2) -> bool {
        let Some(draft) = &mut self.note_draft else { return false };
        let editing = draft.editing.is_some();
        let mut open = true;
        let (mut save, mut cancel) = (false, false);

        Window::new(if editing { "Editar nota" } else { "Nova nota" })
            .id(id.with("janela_nota"))
            .order(Order::Foreground)
            .default_pos(anchor)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let note = &mut draft.note;
                ui.add(
                    TextEdit::multiline(&mut note.text)
                        .hint_text("Escreva sua nota…")
                        .desired_rows(6)
                        .desired_width(NOTE_EDIT_W),
                );
                ui.add_space(6.0);
                Grid::new(id.with("cores_nota"))
                    .num_columns(4)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Fundo:");
                        color_edit_button_srgba(ui, &mut note.background, Alpha::OnlyBlend);
                        ui.label("Texto:");
                        color_edit_button_srgba(ui, &mut note.color, Alpha::OnlyBlend);
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.label("Prévia:");
                note_preview(ui, note);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let valid = !note.text.trim().is_empty();
                    let label = if editing { "Salvar" } else { "Adicionar" };
                    if ui.add_enabled(valid, Button::new(label)).clicked() {
                        save = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Cores padrão").clicked() {
                        let default = Note::default();
                        note.background = default.background;
                        note.color = default.color;
                    }
                });
            });

        if save {
            let Some(draft) = self.note_draft.take() else { return false };
            let mut note = draft.note;
            note.text = note.text.trim_end().to_owned();
            match draft.editing {
                Some(uid) => {
                    if let Some(item) = self.item_mut(uid) {
                        item.note = Some(note);
                    }
                }
                None => self.list_mut(draft.section).push(Item::from_note(note)),
            }
            return true;
        }
        if cancel || !open {
            self.note_draft = None;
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
}

// ---------------------------------------------------------------------------
// Desenho dos itens
// ---------------------------------------------------------------------------

/// Desenha uma lista: atalhos em grade, notas como cartões na largura toda.
fn paint_list(
    ui: &mut Ui,
    id: Id,
    items: &[Item],
    dragging: Option<u64>,
    icons: &mut IconCache,
    out: &mut ListOutput,
) {
    let width = ui.available_width();
    let galleys: Vec<Option<Arc<Galley>>> = items
        .iter()
        .map(|item| {
            item.note
                .as_ref()
                .map(|note| note_galley(ui.painter(), note, width - 2.0 * NOTE_PAD, NOTE_MAX_ROWS))
        })
        .collect();
    let (rects, height) = flow_layout(&galleys, width);
    let (frame, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

    for ((item, rel), galley) in items.iter().zip(rects).zip(galleys) {
        let cell = rel.translate(frame.min.to_vec2());
        let uid = item.uid();
        let ghost = dragging == Some(uid);
        let resp = ui.interact(cell, id.with(("item", uid)), Sense::click_and_drag());
        if resp.drag_started() {
            out.request = Some(ItemRequest::StartDrag(uid));
        }
        out.cells.push((cell, item.is_note()));

        // Nota
        if let (Some(note), Some(galley)) = (&item.note, galley) {
            let fade = if ghost { 0.35 } else { 1.0 };
            let stroke = if resp.hovered() && dragging.is_none() {
                Stroke::new(1.0, ACCENT)
            } else {
                Stroke::new(1.0, Color32::from_black_alpha(50))
            };
            let painter = ui.painter();
            painter.rect(
                cell,
                CornerRadius::same(5),
                note.background.gamma_multiply(fade),
                stroke,
                StrokeKind::Inside,
            );
            let text_pos = cell.min + vec2(NOTE_PAD, NOTE_PAD);
            if ghost {
                painter.galley_with_override_text_color(text_pos, galley, note.color.gamma_multiply(fade));
            } else {
                painter.galley(text_pos, galley, note.color);
            }

            if resp.double_clicked() {
                out.request = Some(ItemRequest::EditNote(uid));
            }
            resp.context_menu(|ui| {
                if ui.button("Editar nota…").clicked() {
                    out.request = Some(ItemRequest::EditNote(uid));
                    ui.close();
                }
                if ui.button("Copiar texto").clicked() {
                    ui.ctx().copy_text(note.text.clone());
                    ui.close();
                }
                ui.separator();
                if ui.button("Remover da mureta").clicked() {
                    out.request = Some(ItemRequest::Remove(uid));
                    ui.close();
                }
            });
            continue;
        }

        // Atalho, pasta, arquivo ou comando
        paint_icon(ui, item, cell, &resp, ghost, icons);
        let info = item.info();
        let broken = matches!(info.target, Target::Broken);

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
                    out.request = Some(ItemRequest::EditCommand(uid));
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
                out.request = Some(ItemRequest::Remove(uid));
                ui.close();
            }
        });
        if dragging.is_none() {
            resp.on_hover_text(info.tooltip.as_str());
        }
    }
}

/// Posições relativas: atalhos fluem em linhas; cada nota ocupa uma linha inteira.
fn flow_layout(galleys: &[Option<Arc<Galley>>], width: f32) -> (Vec<Rect>, f32) {
    let mut rects = Vec::with_capacity(galleys.len());
    let (mut x, mut y, mut row_h) = (0.0_f32, 0.0_f32, 0.0_f32);
    for galley in galleys {
        if let Some(g) = galley {
            if row_h > 0.0 {
                y += row_h + GAP;
                x = 0.0;
                row_h = 0.0;
            }
            let h = (g.size().y + 2.0 * NOTE_PAD).max(NOTE_MIN_H);
            rects.push(Rect::from_min_size(pos2(0.0, y), vec2(width, h)));
            y += h + GAP;
        } else {
            if row_h > 0.0 && x + CELL.x > width + 0.5 {
                y += row_h + GAP;
                x = 0.0;
                row_h = 0.0;
            }
            rects.push(Rect::from_min_size(pos2(x, y), CELL));
            x += CELL.x + GAP;
            row_h = CELL.y;
        }
    }
    let height = if row_h > 0.0 { y + row_h } else { (y - GAP).max(0.0) };
    (rects, height)
}

fn paint_icon(ui: &Ui, item: &Item, cell: Rect, resp: &Response, ghost: bool, icons: &mut IconCache) {
    let ctx = ui.ctx().clone();
    let icon_px = (ICON * ctx.pixels_per_point()).round() as u32;
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let info = item.info();
    let broken = matches!(info.target, Target::Broken);
    let fade = if ghost { 0.35 } else { 1.0 };
    let painter = ui.painter();

    // Destaque ao passar o mouse / pressionar.
    if !ghost {
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(cell, CornerRadius::same(5), Color32::from_white_alpha(50));
        } else if resp.hovered() {
            painter.rect_filled(cell, CornerRadius::same(5), Color32::from_white_alpha(28));
        }
    }

    // Ícone, mantendo a proporção.
    let icon_center = pos2(cell.center().x, cell.top() + 6.0 + ICON / 2.0);
    let texture = icons
        .get(&ctx, &info.icon, icon_px)
        .or_else(|| icons.get(&ctx, info.fallback_icon, icon_px));
    if let Some((texture_id, size)) = texture {
        let draw = size * (ICON / size.max_elem());
        let tint = if broken { Color32::from_white_alpha(100) } else { Color32::WHITE };
        painter.image(
            texture_id,
            Rect::from_center_size(icon_center, draw),
            full_uv,
            tint.gamma_multiply(fade),
        );
    }

    // Nome: até 2 linhas, centralizado, com "…" se passar.
    let color = if broken { Color32::from_gray(150) } else { Color32::WHITE }.gamma_multiply(fade);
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
}

fn note_galley(painter: &Painter, note: &Note, wrap: f32, max_rows: usize) -> Arc<Galley> {
    let (text, color) = if note.text.trim().is_empty() {
        ("(nota vazia)".to_owned(), note.color.gamma_multiply(0.6))
    } else {
        (note.text.trim_end().to_owned(), note.color)
    };
    let mut job = LayoutJob::simple(text, FontId::proportional(NOTE_SIZE), color, wrap.max(10.0));
    job.wrap.max_rows = max_rows;
    painter.layout_job(job)
}

/// Prévia da nota na janela de edição.
fn note_preview(ui: &mut Ui, note: &Note) {
    let galley = note_galley(ui.painter(), note, NOTE_EDIT_W - 2.0 * NOTE_PAD, 4);
    let size = vec2(NOTE_EDIT_W, (galley.size().y + 2.0 * NOTE_PAD).max(NOTE_MIN_H));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), note.background);
    painter.galley(rect.min + vec2(NOTE_PAD, NOTE_PAD), galley, note.color);
}

/// Posição em que o item arrastado entraria, pela posição do ponteiro.
fn insertion_index(cells: &[(Rect, bool)], p: Pos2) -> usize {
    cells
        .iter()
        .position(|&(r, note)| {
            p.y < r.top()
                || if note {
                    p.y < r.center().y
                } else {
                    p.y <= r.bottom() && p.x < r.center().x
                }
        })
        .unwrap_or(cells.len())
}

/// Linha rosa onde o item vai entrar: horizontal entre notas, vertical entre atalhos.
fn paint_drop_marker(painter: &Painter, cells: &[(Rect, bool)], index: usize) {
    let stroke = Stroke::new(2.0, ACCENT);
    let (r, note, after) = match cells.get(index) {
        Some(&(r, note)) => (r, note, false),
        None => match cells.last() {
            Some(&(r, note)) => (r, note, true),
            None => return, // lista vazia: o contorno da coluna basta
        },
    };
    if note {
        let y = if after { r.bottom() + GAP / 2.0 } else { r.top() - GAP / 2.0 };
        painter.hline(r.x_range(), y, stroke);
    } else {
        let x = if after { r.right() + GAP / 2.0 } else { r.left() - GAP / 2.0 };
        painter.vline(x, r.y_range(), stroke);
    }
}

/// Primeira linha não vazia, cortada em `max` caracteres.
fn short(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_owned()
    }
}

// ---------------------------------------------------------------------------
// Geometria e cores
// ---------------------------------------------------------------------------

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

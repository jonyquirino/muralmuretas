//! Integração com o X11 (Muffin/Cinnamon):
//! - hints EWMH que "colam" a janela no desktop (abaixo de tudo, em todos os
//!   workspaces, fora da barra de tarefas);
//! - geometria da área de trabalho (`_NET_WORKAREA`);
//! - região de entrada (extensão SHAPE): só as muralmuretas recebem o mouse.

use std::error::Error;

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::properties::{WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask,
    MapState, PropMode, Rectangle, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Res<T> = Result<T, Box<dyn Error>>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_STATE,
        _NET_WM_STATE_BELOW,
        _NET_WM_STATE_STICKY,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_DESKTOP,
        _NET_WORKAREA,
    }
}

const ALL_DESKTOPS: u32 = 0xFFFF_FFFF;
const NET_WM_STATE_ADD: u32 = 1;
const SOURCE_APPLICATION: u32 = 1;

/// Retângulo em pixels físicos.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Área de trabalho (tela menos os painéis) do desktop 0.
/// Usa uma conexão temporária porque roda antes de a janela existir.
pub fn work_area() -> Res<Geometry> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = &conn.setup().roots[screen];
    let atoms = Atoms::new(&conn)?.reply()?;
    let reply = conn
        .get_property(false, root.root, atoms._NET_WORKAREA, AtomEnum::CARDINAL, 0, 4)?
        .reply()?;
    let values: Vec<u32> = reply.value32().map(|v| v.collect()).unwrap_or_default();

    let mut area = match values[..] {
        [x, y, w, h] if w > 0 && h > 0 => Geometry { x: x as i32, y: y as i32, width: w, height: h },
        _ => Geometry {
            x: 0,
            y: 0,
            width: root.width_in_pixels.into(),
            height: root.height_in_pixels.into(),
        },
    };
    // 1 px a menos: o Muffin trata janela sem borda do tamanho exato do monitor
    // como "tela cheia legada" e a jogaria por cima de tudo (ex.: painel oculto).
    area.height = area.height.saturating_sub(1);
    Ok(area)
}

pub struct DesktopWindow {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
    has_shape: bool,
}

impl DesktopWindow {
    /// Abre uma conexão X11 própria (Rust puro, sem libxcb) para a janela `window`.
    pub fn new(window: Window) -> Res<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        let has_shape = conn.extension_information(shape::X11_EXTENSION_NAME)?.is_some();
        Ok(Self {
            conn,
            root,
            window,
            atoms,
            has_shape,
        })
    }

    /// Antes do mapeamento: estados, geometria e região de entrada vazia.
    /// O Muffin lê tudo quando a janela aparece, então não há "piscada" por cima.
    pub fn set_initial_hints(&self, area: Geometry) -> Res<()> {
        let a = &self.atoms;
        let states = [
            a._NET_WM_STATE_BELOW,
            a._NET_WM_STATE_STICKY,
            a._NET_WM_STATE_SKIP_TASKBAR,
            a._NET_WM_STATE_SKIP_PAGER,
        ];
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            a._NET_WM_STATE,
            AtomEnum::ATOM,
            &states,
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            a._NET_WM_DESKTOP,
            AtomEnum::CARDINAL,
            &[ALL_DESKTOPS],
        )?;

        // Posição/tamanho "definidos pelo usuário" (em pixels): o Muffin respeita
        // e não reposiciona. Corrige também o tamanho em telas com escala != 1.
        let mut hints = WmSizeHints::get_normal_hints(&self.conn, self.window)?
            .reply()?
            .unwrap_or_default();
        hints.position = Some((WmSizeHintsSpecification::UserSpecified, area.x, area.y));
        hints.size = Some((
            WmSizeHintsSpecification::UserSpecified,
            area.width as i32,
            area.height as i32,
        ));
        hints.set_normal_hints(&self.conn, self.window)?;
        self.conn.configure_window(
            self.window,
            &ConfigureWindowAux::new()
                .x(area.x)
                .y(area.y)
                .width(area.width)
                .height(area.height),
        )?;

        // Começa sem região de entrada: até as muralmuretas aparecerem, nada é bloqueado.
        self.set_input_region(&[])?;
        self.conn.flush()?;
        Ok(())
    }

    /// Depois do mapeamento: o EWMH exige pedir ao WM via ClientMessage na root.
    /// Retorna `false` se a janela ainda não estiver visível (tente no próximo frame).
    pub fn request_hints_if_mapped(&self) -> Res<bool> {
        let attrs = self.conn.get_window_attributes(self.window)?.reply()?;
        if attrs.map_state != MapState::VIEWABLE {
            return Ok(false);
        }
        let a = &self.atoms;
        // Cada mensagem _NET_WM_STATE aceita no máximo 2 estados.
        for (s1, s2) in [
            (a._NET_WM_STATE_BELOW, a._NET_WM_STATE_STICKY),
            (a._NET_WM_STATE_SKIP_TASKBAR, a._NET_WM_STATE_SKIP_PAGER),
        ] {
            self.send(
                a._NET_WM_STATE,
                [NET_WM_STATE_ADD, s1, s2, SOURCE_APPLICATION, 0],
            )?;
        }
        self.send(
            a._NET_WM_DESKTOP,
            [ALL_DESKTOPS, SOURCE_APPLICATION, 0, 0, 0],
        )?;
        self.conn.flush()?;
        Ok(true)
    }

    /// Define onde a janela recebe o mouse ([x, y, largura, altura] em pixels,
    /// relativos à janela). Fora desses retângulos o clique vai para o desktop.
    pub fn set_input_region(&self, rects: &[[i32; 4]]) -> Res<()> {
        if !self.has_shape {
            return Ok(());
        }
        let rects: Vec<Rectangle> = rects
            .iter()
            .map(|&[x, y, w, h]| Rectangle {
                x: x.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
                y: y.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
                width: w.clamp(0, u16::MAX.into()) as u16,
                height: h.clamp(0, u16::MAX.into()) as u16,
            })
            .collect();
        self.conn.shape_rectangles(
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            self.window,
            0,
            0,
            &rects,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    fn send(&self, msg_type: u32, data: [u32; 5]) -> Res<()> {
        let event = ClientMessageEvent::new(32, self.window, msg_type, data);
        self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
        Ok(())
    }
}

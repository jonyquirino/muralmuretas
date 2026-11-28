//! Hints EWMH que "colam" a cerca no desktop do Cinnamon (Muffin, X11):
//! abaixo das janelas normais, em todos os workspaces e fora da barra de tarefas.

use std::error::Error;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, MapState, PropMode, Window,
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
    }
}

const ALL_DESKTOPS: u32 = 0xFFFF_FFFF;
const NET_WM_STATE_ADD: u32 = 1;
const SOURCE_APPLICATION: u32 = 1;

pub struct DesktopWindow {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
}

impl DesktopWindow {
    /// Abre uma conexão X11 própria (Rust puro, sem libxcb) para a janela `window`.
    pub fn new(window: Window) -> Res<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        Ok(Self {
            conn,
            root,
            window,
            atoms,
        })
    }

    /// Antes do mapeamento: grava as propriedades direto na janela.
    /// O Muffin lê tudo quando ela aparece, então não há "piscada" por cima.
    pub fn set_initial_hints(&self) -> Res<()> {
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

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, KeyButMask};
use x11rb::rust_connection::RustConnection;

pub struct ExternalClickDetector {
    x11: Option<X11Pointer>,
}

struct X11Pointer {
    connection: RustConnection,
    screen_num: usize,
}

impl Default for ExternalClickDetector {
    fn default() -> Self {
        let x11 = std::env::var_os("DISPLAY")
            .filter(|display| !display.is_empty())
            .and_then(|_| x11rb::connect(None).ok())
            .map(|(connection, screen_num)| X11Pointer {
                connection,
                screen_num,
            });
        Self { x11 }
    }
}

impl ExternalClickDetector {
    pub fn mouse_button_down(&self) -> bool {
        self.x11.as_ref().is_some_and(X11Pointer::mouse_button_down)
    }
}

impl X11Pointer {
    fn mouse_button_down(&self) -> bool {
        let Some(screen) = self.connection.setup().roots.get(self.screen_num) else {
            return false;
        };
        let Ok(cookie) = self.connection.query_pointer(screen.root) else {
            return false;
        };
        let Ok(reply) = cookie.reply() else {
            return false;
        };
        let mask: u16 = reply.mask.into();
        let buttons: u16 = (KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3).into();
        mask & buttons != 0
    }
}

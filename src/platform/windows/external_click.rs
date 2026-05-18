#[derive(Default)]
pub struct ExternalClickDetector;

impl ExternalClickDetector {
    pub fn mouse_button_down(&self) -> bool {
        false
    }
}

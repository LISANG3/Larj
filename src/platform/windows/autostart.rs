use anyhow::{anyhow, Result};

pub fn set_enabled(_enabled: bool) -> Result<()> {
    Err(anyhow!("Windows autostart: not implemented yet"))
}

pub fn is_enabled() -> Result<bool> {
    Err(anyhow!("Windows autostart: not implemented yet"))
}

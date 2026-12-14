use std::io;
use winreg::{
    HKCU,
    enums::{KEY_QUERY_VALUE, KEY_SET_VALUE},
};

pub const PREFERENCES: Preferences<'static> = Preferences(r"Software\Phoenix Print");
const SHOW_PREVIEWS: &str = "ShowPreviews";

pub struct Preferences<'a>(&'a str);

impl Preferences<'_> {
    pub fn show_previews(&self) -> io::Result<bool> {
        let value = HKCU
            .open_subkey_with_flags(self.0, KEY_QUERY_VALUE)
            .and_then(|key| key.get_value::<u32, _>(SHOW_PREVIEWS));
        match value {
            Ok(value) => Ok(value != 0),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(err) => Err(err),
        }
    }

    pub fn set_show_previews(&self, enabled: bool) -> io::Result<()> {
        let (key, _) = HKCU.create_subkey_with_flags(self.0, KEY_SET_VALUE)?;
        key.set_value(SHOW_PREVIEWS, &u32::from(enabled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;
    use winreg::enums::REG_CREATED_NEW_KEY;

    #[test]
    fn previews_start_enabled_and_remember_both_choices() -> io::Result<()> {
        let path = format!(r"Software\PhoenixPrint-Preferences-Test-{}", process::id());
        assert!(Preferences(&path).show_previews()?);
        let (key, disposition) = HKCU.create_subkey(&path)?;
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        drop(key);
        assert!(Preferences(&path).show_previews()?);
        Preferences(&path).set_show_previews(false)?;
        assert!(!Preferences(&path).show_previews()?);
        Preferences(&path).set_show_previews(true)?;
        assert!(Preferences(&path).show_previews()?);
        HKCU.delete_subkey(path)
    }
}

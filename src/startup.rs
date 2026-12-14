use std::{env, ffi::OsString, io};
use winreg::{
    HKCU,
    enums::{KEY_QUERY_VALUE, KEY_SET_VALUE},
};

const NAME: &str = "Phoenix Print";
pub const STARTUP: Startup<'static> = Startup(r"Software\Microsoft\Windows\CurrentVersion\Run");

pub struct Startup<'a>(&'a str);

fn command() -> io::Result<OsString> {
    let mut command = OsString::from("\"");
    command.push(env::current_exe()?);
    command.push("\"");
    Ok(command)
}

impl Startup<'_> {
    pub fn enabled(&self) -> io::Result<bool> {
        let value = HKCU
            .open_subkey_with_flags(self.0, KEY_QUERY_VALUE)
            .and_then(|key| key.get_value::<OsString, _>(NAME));
        match value {
            Ok(value) => Ok(value == command()?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err),
        }
    }

    pub fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        if enabled {
            let (key, _) = HKCU.create_subkey_with_flags(self.0, KEY_SET_VALUE)?;
            key.set_value(NAME, &command()?)
        } else {
            let key = HKCU.open_subkey_with_flags(self.0, KEY_SET_VALUE)?;
            key.delete_value(NAME)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;
    use winreg::enums::REG_CREATED_NEW_KEY;

    #[test]
    fn startup_round_trip_preserves_other_entries() -> io::Result<()> {
        // Exercise the real registry APIs, never the user's logon key.
        let path = format!(r"Software\PhoenixPrint-Test-{}", process::id());
        let (key, disposition) = HKCU.create_subkey(&path)?;
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        key.set_value("Other", &"keep")?;
        let setting = Startup(&path);
        assert!(!setting.enabled()?);
        setting.set_enabled(true)?;
        assert!(Startup(&path).enabled()?);
        let stored: String = key.get_value(NAME)?;
        assert_eq!(stored, format!("\"{}\"", env::current_exe()?.display()));
        setting.set_enabled(false)?;
        assert!(!setting.enabled()?);
        assert_eq!(key.get_value::<String, _>("Other")?, "keep");
        drop(key);
        HKCU.delete_subkey(path)
    }
}

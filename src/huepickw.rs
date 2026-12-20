//! Starts `huepick tray` with no console window, for the Startup folder or the
//! Run key; a console program started from Explorer always opens one.

#![windows_subsystem = "windows"]

fn main() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(me) = std::env::current_exe() else { return };
        let _ = std::process::Command::new(me.with_file_name("huepick.exe"))
            .arg("tray")
            .args(std::env::args_os().skip(1))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

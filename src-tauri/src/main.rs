#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut arguments = std::env::args_os().skip(1);
        match arguments
            .next()
            .as_deref()
            .and_then(std::ffi::OsStr::to_str)
        {
            Some("--lan-receiver") => {
                if let Some(path) = arguments.next() {
                    frog_lib::run_lan_receiver(path.into());
                }
                return;
            }
            Some("--enable-startup") => {
                if let Err(error) = frog_lib::enable_windows_startup() {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
                return;
            }
            _ => {}
        }
    }
    frog_lib::run();
}

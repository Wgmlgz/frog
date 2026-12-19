#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let mut startup = std::env::args_os().skip(1);
    let command = startup.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("--import-bosch")) {
        let result = (|| {
            let path = startup.next().ok_or("Missing frog.toml path")?;
            let name = startup
                .next()
                .and_then(|v| v.into_string().ok())
                .ok_or("Missing dishwasher name")?;
            let address = startup
                .next()
                .and_then(|v| v.into_string().ok())
                .ok_or("Missing dishwasher address")?;
            frog_lib::import_bosch_profile(path.into(), name, address)
        })();
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("--headless")) {
        let Some(directory) = startup.next() else {
            eprintln!("Usage: frog --headless DATA_DIRECTORY");
            std::process::exit(2);
        };
        if let Err(error) = frog_lib::run_headless(directory.into()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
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

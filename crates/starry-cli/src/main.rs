mod cli;
mod embedded;

use std::process::ExitCode;

use clap::Parser;

#[cfg(windows)]
fn enable_utf8_console() {
    const CP_UTF8: u32 = 65001;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleOutputCP(code_page_id: u32) -> i32;
        fn SetConsoleCP(code_page_id: u32) -> i32;
    }
    unsafe {
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }
}

#[cfg(not(windows))]
fn enable_utf8_console() {}

fn main() -> ExitCode {
    enable_utf8_console();

    let parsed = cli::Cli::parse();
    eprintln!("starry version {}", cli::BUILD_VERSION);

    match cli::dispatch(parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

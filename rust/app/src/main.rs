#![forbid(unsafe_code)]

mod auth;
mod cli;
mod client;
mod content;
mod display;
mod interact;
mod user;

use std::fmt;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;

use crate::cli::Cli;
use crate::client::ZhihuClient;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayVersion => {
            println!("zhihu-cli, version {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            return if code == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            };
        }
    };

    if cli.verbose {
        env_logger::Builder::new()
            .filter_module("zhihu", log::LevelFilter::Debug)
            .init();
    }

    match cli.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !error.is::<SilentExit>() {
                display::error(&format!("{error:#}"));
            }
            ExitCode::FAILURE
        }
    }
}

fn authenticated_client() -> Result<ZhihuClient> {
    let cookies = auth::load_cookies()?.context("Not authenticated — run zhihu login")?;
    ZhihuClient::new(&cookies)
}

#[derive(Debug)]
struct SilentExit;

impl fmt::Display for SilentExit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("command exited after reporting an error")
    }
}

impl std::error::Error for SilentExit {}

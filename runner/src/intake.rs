//! CLI submission and the version-one reference packet receiver.
mod cli;
mod fsutil;
mod packet;
mod project;
mod route;
mod state;

#[cfg(test)]
mod tests;

use std::path::Path;

pub fn run(base: &Path, args: &[String]) -> Result<(), String> {
    let base = base.canonicalize().map_err(fsutil::io_error)?;
    cli::run(&base, args).map_err(|error| state::clean(&error, 250))
}

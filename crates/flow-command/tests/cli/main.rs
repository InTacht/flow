//! Command-line contracts, through the installed binary interface.
#[cfg(unix)]
mod check;
#[cfg(unix)]
mod open_files;
#[cfg(unix)]
mod runtime;
#[cfg(unix)]
mod tui;

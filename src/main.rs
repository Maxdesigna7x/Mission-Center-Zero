mod app;
mod data;
mod gpu;
mod icons;
mod lists;
mod paint;
mod plots;
mod tcp;
mod ui;
mod web_apps;
mod window;
use data::{command, files, number};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    window::run()
}

#[cfg(test)]
mod usage;

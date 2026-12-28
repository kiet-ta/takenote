mod edit;
pub mod math;
mod merge;
mod paper;
pub mod pdf;
mod search;
mod store;
mod ui;

fn main() -> gtk4::glib::ExitCode {
    ui::run()
}

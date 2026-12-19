mod edit;
mod merge;
mod paper;
mod search;
mod store;
mod ui;

fn main() -> gtk4::glib::ExitCode {
    ui::run()
}

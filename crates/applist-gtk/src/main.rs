use adw::prelude::*;
use adw::{Application, ApplicationWindow};
use gtk::Builder;

const APP_ID: &str = "io.github.sircesarium.Applist";

fn main() {
    let app = Application::builder().application_id(APP_ID).build();

    app.connect_activate(build_ui);
    app.run();
}

fn build_ui(app: &Application) {
    let builder = Builder::from_string(include_str!(concat!(env!("OUT_DIR"), "/window.ui")));
    let window: ApplicationWindow = builder
        .object("window")
        .expect("window.ui defines the window object");

    window.set_application(Some(app));
    window.present();
}

//! Passerelle : des fonctions en plus pour macOS, depuis la barre des menus.

mod app;
mod ax;
mod calendar;
mod center;
mod date;
mod icons;
mod lang;
mod login;
mod menus;
mod mixer;
mod permissions;
mod scroll;
mod settings;
mod sky;
mod sound;
mod ui;
mod wheel;
mod window;

use lang::t;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("passerelle {}", env!("CARGO_PKG_VERSION")),
        Some("--etat" | "--status") => app::describe(),
        Some("--help" | "--aide" | "-h") => {
            println!("passerelle           {}", t("ouvre l'application", "open the app"));
            println!(
                "passerelle --status  {}",
                t("décrit ce que voit Passerelle", "describe what Passerelle sees")
            );
        }
        _ => app::run(),
    }
}

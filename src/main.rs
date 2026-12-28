//! Passerelle : des fonctions en plus pour macOS, depuis la barre des menus.

mod app;
mod ax;
mod calendar;
mod center;
mod date;
mod icons;
mod import;
mod lang;
mod login;
mod menus;
mod mixer;
mod permissions;
mod player;
mod previews;
mod scroll;
mod servers;
mod settings;
mod sky;
mod sound;
mod ui;
mod wheel;
mod window;

use lang::t;
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("passerelle {}", env!("CARGO_PKG_VERSION")),
        Some("--etat" | "--status") => app::describe(),
        Some("--windows" | "--fenetres") => list_windows(),
        Some("--servers" | "--serveurs") => list_servers(),
        Some("--dock") => println!("{:#?}", player::dock::read(player::app::main_thread())),
        #[cfg(debug_assertions)]
        Some("--draw") => {
            let mut files = std::env::args().skip(2);
            let target = files.next().unwrap_or_else(|| "planche.png".into());
            player::sample::draw(player::app::main_thread(), &target, files.next().as_deref());
        }
        Some("--help" | "--aide" | "-h") => {
            println!("passerelle            {}", t("ouvre l'application", "open the app"));
            for (option, what) in [
                ("--status ", t("décrit ce que voit Passerelle", "describe what Passerelle sees")),
                ("--windows", t("liste les fenêtres", "list windows")),
                ("--servers", t("liste les serveurs de développement", "list dev servers")),
                ("--dock   ", t("décrit le Dock", "describe the Dock")),
            ] {
                println!("passerelle {option} {what}");
            }
        }
        _ => app::run(),
    }
}

/// Fenêtres connues des aperçus, pour comprendre pourquoi l'une d'elles manque.
fn list_windows() {
    ax::limit_waiting();
    if !ax::trusted() {
        println!("{}", t("Autorisation « Accessibilité » manquante.", "Accessibility permission missing."));
        return;
    }
    for app in NSWorkspace::sharedWorkspace().runningApplications() {
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        let start = std::time::Instant::now();
        let windows = previews::windows::list(&[app.processIdentifier()]);
        let name = app.localizedName().map(|n| n.to_string()).unwrap_or_default();
        println!("{name} ({} ms)", start.elapsed().as_millis());
        for w in windows {
            let state = if w.minimized { t("réduite", "minimized") } else { "" };
            println!("  {:<7} {:>5}x{:<5} {state:<9} {}", w.id, w.size.width, w.size.height, w.title);
        }
    }
}

fn list_servers() {
    let servers = servers::scan::scan(&servers::scan::listening());
    for s in &servers {
        let ports: Vec<String> = s.ports.iter().map(servers::scan::Port::address).collect();
        println!("{:<20} {:<32} {}", s.project, ports.join(", "), s.summary());
    }
    println!("{}", servers::lang::count(servers.len()));
}

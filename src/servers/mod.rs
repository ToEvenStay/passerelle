//! Voir, ouvrir et arrêter les serveurs de développement. Vient de la version Mac de Vigie.
//!
//! `scan`, `launch`, `board` et `actions` viennent presque tels quels de Vigie, qui continue
//! sous Windows : une correction dans l'une vaut en général pour l'autre.

mod actions;
pub mod app;
mod board;
pub mod dock;
pub mod lang;
mod launch;
mod menu;
pub mod scan;
mod sys;
mod window;

/// Reprend les favoris de Vigie, sans toucher à son fichier.
pub fn import() {
    let Some(new) = sys::data_dir() else { return };
    let old = new.with_file_name("Vigie").join("favorites.json");
    let target = new.join("servers.json");
    if old.is_file() && !target.exists() && std::fs::create_dir_all(&new).is_ok() {
        let _ = std::fs::copy(old, target);
    }
}

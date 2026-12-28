//! Réglages, conservés par macOS dans les préférences de l'app.

use crate::scroll::Rule;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUserDefaults};
use std::collections::{BTreeMap, HashMap};

fn store() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flag {
    MouseVertical,
    MouseHorizontal,
    PadVertical,
    PadHorizontal,
    HideMenus,
    Calendar,
    Weeks,
    Events,
    Sound,
    /// Bouton du volume des apps. Sans lui, les volumes choisis restent appliqués.
    SoundButton,
    /// Volume du Mac à la molette, sur l'icône du son.
    Wheel,
    /// Icône de Passerelle dans la barre.
    Icon,
    /// Repli des icônes. Désactivé, les choix sont gardés.
    Tidy,
    /// Date et heure au centre de la barre.
    Center,
    /// Aperçu des fenêtres au survol du Dock.
    Previews,
    /// Lecteur Spotify à côté du Dock.
    Player,
    /// Serveurs de développement, et leur bouton.
    Servers,
}

impl Flag {
    fn key(self) -> Retained<NSString> {
        NSString::from_str(match self {
            Self::MouseVertical => "mouseVertical",
            Self::MouseHorizontal => "mouseHorizontal",
            Self::PadVertical => "padVertical",
            Self::PadHorizontal => "padHorizontal",
            Self::HideMenus => "hideMenus",
            Self::Calendar => "calendar",
            Self::Weeks => "weeks",
            Self::Events => "events",
            Self::Sound => "sound",
            Self::SoundButton => "soundButton",
            Self::Wheel => "wheelVolume",
            Self::Icon => "icon",
            Self::Tidy => "tidy",
            Self::Center => "centerClock",
            Self::Previews => "previews",
            Self::Player => "player",
            Self::Servers => "servers",
        })
    }

    /// Au premier lancement : la molette à l'ancienne, le trackpad comme macOS le veut.
    fn default(self) -> bool {
        !matches!(
            self,
            Self::MouseHorizontal
                | Self::PadVertical
                | Self::PadHorizontal
                | Self::Weeks
                | Self::Events
                | Self::Center
        )
    }

    pub fn get(self) -> bool {
        let store = store();
        if store.objectForKey(&self.key()).is_none() { self.default() } else { store.boolForKey(&self.key()) }
    }

    pub fn set(self, on: bool) {
        store().setBool_forKey(on, &self.key());
    }
}

/// Lignes par cran lent de molette ; 0 laisse faire macOS.
pub fn step() -> i64 {
    let key = NSString::from_str("wheelStep");
    if store().objectForKey(&key).is_none() { 3 } else { store().integerForKey(&key).clamp(0, 10) as i64 }
}

pub fn set_step(step: i64) {
    store().setInteger_forKey(step as isize, &NSString::from_str("wheelStep"));
}

pub fn mouse() -> Rule {
    Rule { vertical: Flag::MouseVertical.get(), horizontal: Flag::MouseHorizontal.get(), step: step() }
}

pub fn pad() -> Rule {
    Rule { vertical: Flag::PadVertical.get(), horizontal: Flag::PadHorizontal.get(), step: 0 }
}

fn dictionary(key: &str) -> Vec<(String, Retained<AnyObject>)> {
    let Some(found) = store().dictionaryForKey(&NSString::from_str(key)) else { return Vec::new() };
    let (keys, values) = found.to_vecs();
    keys.iter().map(|k| k.to_string()).zip(values).collect()
}

fn set_dictionary<T: objc2::Message + AsRef<AnyObject>>(key: &str, entries: Vec<(String, Retained<T>)>) {
    let keys: Vec<_> = entries.iter().map(|(k, _)| NSString::from_str(k)).collect();
    let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<&T> = entries.iter().map(|(_, v)| &**v).collect();
    let whole = NSDictionary::from_slices(&keys, &values);
    // SAFETY: chaînes et nombres sont acceptés par les préférences.
    unsafe { store().setObject_forKey(Some(&whole), &NSString::from_str(key)) };
}

/// Volume des apps qui ne sont pas à 100 %, par identifiant.
pub fn volumes() -> HashMap<String, f32> {
    let entries = dictionary("volumes").into_iter();
    entries.filter_map(|(id, v)| Some((id, v.downcast_ref::<NSNumber>()?.as_f32().clamp(0.0, 1.0)))).collect()
}

pub fn set_volume(id: &str, volume: f32) {
    let mut volumes = volumes();
    if volume < 0.999 {
        volumes.insert(id.to_string(), volume);
    } else {
        volumes.remove(id);
    }
    set_dictionary("volumes", volumes.into_iter().map(|(id, v)| (id, NSNumber::new_f32(v))).collect());
}

/// Groupe de chaque icône rangée, par identifiant d'app. Une icône absente reste visible.
/// Le groupe sans nom est celui du bouton principal.
pub fn places() -> BTreeMap<String, String> {
    let entries = dictionary("places").into_iter();
    entries.filter_map(|(id, v)| Some((id, v.downcast_ref::<NSString>()?.to_string()))).collect()
}

/// Les places qui comptent en ce moment : aucune si le repli est désactivé.
pub fn active_places() -> BTreeMap<String, String> {
    if Flag::Tidy.get() { places() } else { BTreeMap::new() }
}

pub fn set_place(id: &str, group: Option<&str>) {
    let mut places = places();
    match group {
        Some(group) => places.insert(id.to_string(), group.to_string()),
        None => places.remove(id),
    };
    save_places(places);
}

fn save_places(places: BTreeMap<String, String>) {
    set_dictionary("places", places.into_iter().map(|(id, g)| (id, NSString::from_str(&g))).collect());
}

/// Groupe créé par l'utilisateur, avec son propre bouton.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub name: String,
    pub symbol: String,
}

/// Symboles proposés pour un groupe.
pub const SYMBOLS: [&str; 10] = [
    "folder",
    "star",
    "briefcase",
    "hammer",
    "music.note",
    "message",
    "cloud",
    "gamecontroller",
    "bolt",
    "house",
];

pub fn groups() -> Vec<Group> {
    let Some(names) = store().stringArrayForKey(&NSString::from_str("groups")) else { return Vec::new() };
    let one = |line: String| {
        let (symbol, name) = line.split_once(' ')?;
        Some(Group { name: name.to_string(), symbol: symbol.to_string() })
    };
    names.iter().filter_map(|n| one(n.to_string())).collect()
}

pub fn set_groups(groups: &[Group]) {
    let lines: Vec<_> =
        groups.iter().map(|g| NSString::from_str(&format!("{} {}", g.symbol, g.name))).collect();
    // SAFETY: un tableau de chaînes est accepté par les préférences.
    unsafe {
        store().setObject_forKey(Some(&NSArray::from_retained_slice(&lines)), &NSString::from_str("groups"));
    }
}

/// Supprime un groupe ; ses icônes redeviennent visibles.
pub fn remove_group(name: &str) {
    let mut groups = groups();
    groups.retain(|g| g.name != name);
    set_groups(&groups);
    let mut places = places();
    places.retain(|_, group| group != name);
    save_places(places);
}

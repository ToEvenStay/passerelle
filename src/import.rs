//! Reprise des réglages de Lucarne, Ponton et Vigie, une seule fois. Rien n'y est modifié :
//! ces apps marchent toujours si on y revient.

use crate::servers;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSString, NSUserDefaults};

const DONE: &str = "imported";

/// App d'origine, son réglage, et son nom ici.
const SETTINGS: [(&str, &str, &str); 7] = [
    ("com.toevenstay.lucarne", "single", "previewSingle"),
    ("com.toevenstay.lucarne", "size", "previewSize"),
    ("com.toevenstay.ponton", "side", "playerSide"),
    ("com.toevenstay.ponton", "anchor", "playerAnchor"),
    ("com.toevenstay.ponton", "hideClosed", "playerHideClosed"),
    // L'accord de Spotify n'est pas repris : il change à chaque usage, et ne vaut que pour une app.
    ("com.toevenstay.ponton", "client", "spotifyClient"),
    ("com.toevenstay.vigie", "dock", "serversDock"),
];

/// À appeler avant de lire le moindre réglage.
pub fn once() {
    let store = NSUserDefaults::standardUserDefaults();
    if store.boolForKey(&NSString::from_str(DONE)) {
        return;
    }
    for (app, old, new) in SETTINGS {
        let new = NSString::from_str(new);
        let value = store
            .persistentDomainForName(&NSString::from_str(app))
            .and_then(|domain| domain.objectForKey(&NSString::from_str(old)));
        if let Some(value) = value.filter(|_| store.objectForKey(&new).is_none()) {
            let value: &AnyObject = &value;
            // SAFETY: la valeur vient elle-même de préférences.
            unsafe { store.setObject_forKey(Some(value), &new) };
        }
    }
    servers::import();
    store.setBool_forKey(true, &NSString::from_str(DONE));
}

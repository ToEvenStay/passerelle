# Timonerie

Petite app macOS native, écrite en Rust, qui complète la barre des menus et le Dock :
calendrier, volume de chaque app, sens du défilement, aperçu des fenêtres, Spotify et
serveurs de développement. Elle réunit Passerelle, Lucarne, Ponton et Vigie pour Mac.

![Les icônes dépliées et le volume des apps](docs/timonerie.png)

**[timonerie.toevenstay.com](https://timonerie.toevenstay.com)** · [English](README.md)

## Installer

macOS 14.4 ou plus récent, Apple Silicon. Replier les icônes et retirer l'heure de
macOS demandent macOS 27.0 à 27.3. Timonerie a été essayée sous macOS 27.0.1.

```sh
curl -fsSL https://timonerie.toevenstay.com/install.sh | sh
```

Ou téléchargez [Timonerie.dmg](https://github.com/ToEvenStay/timonerie/releases/latest/download/Timonerie.dmg)
et glissez Timonerie dans Applications. L'app n'a pas de certificat Apple payant : macOS
bloque donc la première ouverture d'une copie téléchargée par un navigateur. Autorisez-la
dans Réglages Système, Confidentialité et sécurité, « Ouvrir quand même ».

## Ce qu'elle fait

- **Icônes** : vos favorites restent visibles, les autres se replient derrière une flèche,
  toujours tout à gauche, et se déplient au survol. Vous pouvez créer des groupes, chacun
  avec son symbole, et ranger ou masquer aussi les boutons de Timonerie.
- **Menus** : Fichier, Édition, Affichage… sont masqués. Passez le pointeur sur le nom de
  l'app ou juste à sa droite, et ils reviennent.
- **Volume** : un curseur par app qui joue du son. Une app laissée à 100 % n'est pas touchée.
  Et la molette, au-dessus de l'icône du son de macOS, règle le volume du Mac.
- **Calendrier** : la date dans la barre, le mois d'un clic. En option, les rendez-vous de
  l'app Calendrier et les numéros de semaine, ou la date et l'heure au centre de la barre, à
  la place de l'heure de macOS.
- **Défilement** : la souris et le trackpad ont chacun leur sens, vertical et horizontal. Un
  cran lent de molette avance d'autant de lignes que vous voulez.
- **Aperçus** : survolez une app dans le Dock pour voir ses fenêtres. Un clic y mène.
- **Spotify** : pochette, commandes et volume dans l'espace libre à côté du Dock. En option,
  les likes et les playlists, avec un compte Premium et un identifiant créé chez Spotify.
- **Serveurs** : vos serveurs de développement en cours, à ouvrir, arrêter ou relancer.

Chaque fonction se désactive dans les réglages. Pas de compte, pas de statistiques.
Seul le lecteur se connecte à Internet, chez Spotify : pour les pochettes, et pour les likes
et les playlists si vous les reliez.

## Venir de Passerelle, Lucarne, Ponton ou Vigie

Timonerie est le nouveau nom de Passerelle : elle en garde les réglages. Mettez l'ancienne à
la corbeille.

À sa première ouverture, Timonerie reprend leurs réglages et les favoris de Vigie, sans rien
y changer. Il reste à relier de nouveau les likes et les playlists. Tant que l'une de ces apps
est ouverte, elle garde sa fonction : quittez-la, et retirez-la de l'ouverture au démarrage.

## Autorisations

| Autorisation | Pour |
| --- | --- |
| Accessibilité | Trouver les menus, les icônes et les fenêtres, inverser le défilement |
| Enregistrement de l'écran | Copier votre fond d'écran par-dessus les menus, dessiner les aperçus |
| Enregistrement du son du système | Rejouer une app plus bas quand vous baissez son curseur |
| Calendriers | Montrer vos rendez-vous, si vous le demandez |
| Automatisation | Piloter Spotify et Musique, au premier clic sur leurs commandes |

Ni l'écran ni le son ne sont enregistrés. Après une mise à jour, macOS peut redemander ces
autorisations : sans certificat payant, il prend chaque version pour une nouvelle app.

## Limites

- **macOS 27.4** : rien d'officiel ne permet de replier les icônes des autres apps. Timonerie
  passe par une fonction privée, qu'Apple bloque dans la première bêta de macOS 27.4
  ([signalement](https://github.com/consolelabs/hidden/issues/646)). Toutes les icônes restent
  alors visibles, l'heure de macOS reste à droite, et les autres fonctions continuent.
- Tant que des icônes sont repliées ou que l'heure est au centre, macOS cache aussi l'icône de concentration,
  « À l'écoute » et la pastille du micro.
- Seules les apps du dossier Applications peuvent rester visibles pendant ce temps.
- La Magic Mouse se règle avec le trackpad : macOS ne les distingue pas.
- Si Scroll Reverser est ouvert, Timonerie le laisse inverser le défilement.
- Avec ses fonctions privées, Timonerie ne peut pas être sur l'App Store, et une mise à jour
  de macOS peut en casser une partie.

## Compiler

    cargo test
    ./paquet/creer-app.sh            # dist/Timonerie.dmg
    ./paquet/creer-app.sh --local    # dist/Timonerie.app, signée par votre certificat

Il faut [Rust](https://rustup.rs) et les outils en ligne de commande de Xcode. Avec
`--local`, macOS garde les autorisations d'une compilation à l'autre. Le rôle de chaque
fichier est dans le [README anglais](README.md#build).

## Merci

[Hidden Bar](https://github.com/consolelabs/hidden) (MIT) a montré comment replier les icônes
sous macOS 27, et [Scroll Reverser](https://github.com/pilotmoon/Scroll-Reverser) (Apache 2.0)
comment traiter un cran de molette. Aucun code n'en est repris.

## Licence

[MIT](LICENSE)

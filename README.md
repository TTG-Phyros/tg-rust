<p align="center">
  <img src="crates/app/assets/logo.png" width="96" alt="Logo de tg-rust" />
</p>

<h1 align="center">tg-rust</h1>

<p align="center">
  <strong>Le timegrapher logiciel pour débutants : un micro suffit pour savoir comment va votre montre.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.88%2B-000000?logo=rust&logoColor=white" alt="Rust 1.88+" />
  <img src="https://img.shields.io/badge/interface-egui-0A5BC4" alt="Interface egui" />
  <img src="https://img.shields.io/badge/Windows%20%C2%B7%20Linux-supportés-1E8E3E" alt="Windows et Linux" />
  <img src="https://img.shields.io/badge/licence-GPL--2.0--only-B25000" alt="Licence GPL-2.0-only" />
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/captures/mesure-sombre.png" />
    <img src="docs/captures/mesure.png" width="900" alt="Vue Mesure : verdict « Votre montre est en bonne santé », cadran de marche à +6,5 s/j, jauges de beat error et d'amplitude" />
  </picture>
</p>

tg-rust mesure une montre mécanique avec un simple micro branché sur
l'ordinateur. Il affiche sa **marche** (avance ou retard, en secondes par
jour), son **beat error** (asymétrie entre le tic et le tac, en
millisecondes) et son **amplitude** (en degrés). Il les explique ensuite en
clair, avec des voyants et des conseils.

> **Essayer sans micro ni montre** : `cargo run --release -p tg-app -- demo/montre_demo.wav`
> ouvre l'application sur un enregistrement de démonstration.

Ce dépôt est un fork de vacaboja/tg, dont le code d'origine est conservé
dans `legacy/`. C'est un portage en Rust du programme
[tg](https://github.com/vacaboja/tg), écrit par **Marcello Mamino** avec
les contributions de Stefan Talpalaru, Rob, Trent Piepho, Jeff Epler,
Dom Morgan, Andy Hull, AlexWithBeard et des autres contributeurs de tg.
Tout le traitement du signal (filtres, autocorrélation, détection de la
période, calcul de l'amplitude) vient de tg. Chaque fonction portée cite
son fichier C d'origine.

Le portage ajoute :

- une **calibration de la carte son par Internet (NTP)**, sans aucun
  appareil ;
- un **assistant** de première utilisation ;
- un **diagnostic en clair** ;
- un **catalogue de calibres** sourcé, qui règle l'angle de levée (ou un angle
  personnalisé) ;
- un **test en six positions** ;
- des **fiches de montres** avec historique, export CSV et rapport PDF ; un clic
  sur une montre dans la barre latérale applique ses réglages (calibre, cadence,
  angle de levée) ;
- une **mesure guidée** pas à pas de la montre choisie (« Montre à mesurer ») ;
- une **image à partager** de chaque mesure, pour une annonce de vente ou un
  forum (historique de la montre, menu **…** de la mesure) ;
- l'**enregistrement et la relecture** de fichiers WAV ;
- une partie **Paramètres**, dont le choix du micro ;
- une interface **claire ou sombre**, qui peut suivre le thème du système.

## Aperçu

| Calibration de la carte son | Paramètres |
| --- | --- |
| ![Vue Calibration : calibration NTP sans appareil ou avec une montre à quartz](docs/captures/calibration.png) | ![Vue Paramètres : micro, mesure, calibre, calibration NTP](docs/captures/parametres.png) |

D'autres captures et les résultats attendus sont dans
[docs/DEMO.md](docs/DEMO.md).

Licence : GNU GPL version 2 uniquement (`GPL-2.0-only`), comme tg. Voir
`LICENSE`.

## Installation

Des exécutables prêts à l'emploi pour Windows et Linux (x86_64) sont publiés
sur la page [Releases](https://github.com/TTG-Phyros/tg-rust/releases). Sous
Linux, il faut les bibliothèques ALSA, GTK 3 et xkbcommon (présentes sur la
plupart des bureaux).

Pour compiler soi-même, il faut [Rust](https://rustup.rs) stable (1.88 ou plus récent).

```
git clone https://github.com/TTG-Phyros/tg-rust.git
cd tg-rust
cargo build --release
```

Les exécutables sont produits dans `target/release/` :

- `tg-rust` (`tg-rust.exe` sous Windows) : l'application graphique ;
- `tg-cli` : l'outil en ligne de commande.

### Systèmes

- **Windows** : rien d'autre à installer (son par WASAPI).
- **Linux** : installer les en-têtes ALSA et ceux de la fenêtre. Sous
  Debian ou Ubuntu : `sudo apt install libasound2-dev libxkbcommon-dev
  libgtk-3-dev`. Le son passe par ALSA ; PulseAudio et PipeWire sont
  accessibles par leur couche ALSA.
- **macOS** : hors périmètre testé, mais aucune dépendance ne l'empêche.

## Premier usage

1. Branchez un micro. Un micro-cravate ou un micro de contact (piezo)
   posé contre la montre donne de bien meilleurs résultats que le micro
   intégré d'un portable.
2. Lancez `tg-rust`. L'**assistant** vous guide : choix du micro et
   vumètre, placement de la montre, écoute, confirmation de la cadence,
   choix du calibre (qui règle l'angle de levée), puis proposition de
   calibrer la carte son.
3. Laissez la montre contre le micro sans la toucher. Les valeurs se
   stabilisent en une dizaine de secondes. Le diagnostic n'apparaît
   qu'une fois la mesure stable.
4. Pour garder les résultats, ajoutez votre montre (bouton **+** de la barre
   latérale). Sa page vous guide ensuite : placement,
   stabilisation, enregistrement.

La **bande papier** trace un point par battement, le plus récent en haut.
Des traces verticales indiquent une montre à l'heure. Des traces penchées
vers la droite en montant indiquent une montre qui avance.

Pour relire un enregistrement : `tg-rust fichier.wav`, ou faites glisser
le fichier sur la fenêtre.

### En ligne de commande

```
tg-cli analyze enregistrement.wav            # mesure (texte ; --json possible)
tg-cli analyze enregistrement.wav --la 50    # angle de levée du calibre
tg-cli synth --out essai.wav --bph 28800 --rate 5 --amp 270
tg-cli quartz quartz.wav                     # calibration par montre à quartz
tg-cli devices                               # liste des micros
```

`tg-cli --help` détaille les options.

## Calibration NTP de la carte son

Le quartz d'une carte son n'est pas exact. Une erreur de 20 ppm fausse la
marche mesurée d'environ 1,7 s/j. tg proposait déjà une calibration avec
une montre à quartz ; tg-rust la conserve et ajoute une méthode **sans
aucun appareil**.

1. Ouvrez l'onglet **Calibration** avec le micro qui servira aux mesures.
   Il n'est pas nécessaire qu'une montre soit posée.
2. Cliquez sur **Lancer la calibration NTP**. Le logiciel compte les
   échantillons fournis par la carte son et les compare, par salves
   espacées d'environ 5 minutes, à l'heure exacte donnée par des serveurs
   de temps (`pool.ntp.org` par défaut ; modifiable dans les Paramètres).
3. Une barre indique l'étape en cours et le temps restant prévu ; l'erreur
   estimée (en ppm et en s/j) et son incertitude à 95 % s'affichent après
   trois salves. La calibration s'arrête d'elle-même
   quand l'incertitude passe sous la cible (0,3 s/j par défaut), en
   général en 45 à 60 minutes. Si le micro n'a pas de calibration
   valable (absente ou plus vieille que l'âge maximal), la mesure
   commence en fait, sans s'afficher, dès son ouverture : après une heure
   passée à mesurer des montres, le résultat est souvent disponible au
   clic.
4. Le résultat est enregistré pour ce couple micro + fréquence, avec sa
   date et son incertitude. Il est ensuite appliqué automatiquement. Une
   recalibration est proposée au bout de 30 jours.

Conseils :

- le quartz dérive avec la température : calibrez l'ordinateur **déjà
  chaud**, dans les conditions de mesure ;
- une perte d'échantillons ou un saut d'horloge détecté interrompt la
  calibration plutôt que de produire un résultat faux ;
- si aucun serveur ne répond, le logiciel se replie sur l'horloge de
  l'ordinateur, mais seulement si le système la déclare synchronisée
  (`timedatectl` sous Linux, `w32tm` sous Windows), et il l'indique.

## Limites connues

- Les résultats de parité viennent d'un **générateur synthétique**
  (`tg-cli synth`) et de la lecture du code C. tg n'a pas pu être compilé
  sous Windows pour une comparaison directe (voir `docs/BILAN.md`).
- **L'amplitude est surestimée** de quelques degrés à haute amplitude :
  jusqu'à +5 à +7° au-delà de 300° quand l'analyse se fait à 22 050 Hz,
  c'est-à-dire avec une carte réglée à 22 050 Hz ou en mode économe.
  Préférez 44,1 kHz ou plus.
- Une montre à 12 000 bph qui avance beaucoup peut ne pas être mesurée en
  mode économe.
- L'incertitude NTP annoncée est prudente (environ 1,5 fois l'erreur
  réelle en simulation). Un saut de l'heure de référence de moins de
  quelques dizaines de millisecondes peut passer inaperçu et fausser le
  résultat d'environ 0,5 s/j.
- Un changement durable de latence du pilote audio pendant une calibration
  NTP est pris pour une perte d'échantillons : la calibration est
  interrompue, sans faux résultat.
- Les dates des exports CSV, PDF et image sont en temps universel (UTC).
- Les seuils du diagnostic d'amplitude et de beat error sont des valeurs
  d'usage, pas des normes. Ils sont réglables dans un fichier TOML (voir
  `crates/app/assets/seuils.toml`).
- Le format de sauvegarde `.tgj` de tg n'est pas repris (remplacé par le
  WAV et l'historique SQLite).

## Documentation

- `docs/ANALYSE_TG.md` : fonctionnement de tg ;
- `docs/PLAN.md` : plan du portage ;
- `docs/DECISIONS.md` : choix et hypothèses ;
- `docs/INTERFACES.md` : contrats entre les crates ;
- `docs/TESTS.md` : tests et couverture ;
- `docs/IDEES.md` : pistes ;
- `docs/BILAN.md` : bilan ;
- `docs/DEMO.md` : démonstration avec captures.

Organisation du code :

- `crates/core` : traitement du signal, sans audio ni interface ;
- `crates/audio` : capture du micro ;
- `crates/calib` : calibration NTP et quartz ;
- `crates/app` : application graphique ;
- `crates/cli` : outil en ligne de commande.

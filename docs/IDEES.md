# Idées

Pistes relevées pendant le portage. Coût estimé : **faible** (moins d'une
demi-journée), **moyen** (une à trois journées), **élevé** (au-delà).

## Faites (peu coûteuses)

| Idée | Où |
|---|---|
| `tg-cli devices` : liste des micros, avec leurs fréquences | `crates/cli` |
| Ouvrir un WAV au lancement (`tg-rust fichier.wav`), ou en le glissant sur la fenêtre | application |
| Vue de départ choisie en ligne de commande (`--vue`), utile pour les captures et la documentation | application |
| Relecture accélérée des enregistrements (×1, ×4, ×16) | vue Mesure |
| Mise de côté (`.bak`) d'un fichier de paramètres ou de calibrations illisible | application |
| Seuils du diagnostic et base de calibres surchargeables par des fichiers TOML | `assets/` |
| Script de démonstration unique, avec comparaison chiffrée | `demo/demo.ps1` |

## À faire

### Mesure

- **Correction de température de la carte son** (moyen). Mesurer la
  calibration à deux températures, en lisant un capteur de l'ordinateur
  quand il existe, et interpoler. C'est le principal reste d'erreur après
  une calibration NTP.
- **Recalibration NTP en tâche de fond** (moyen). Une salve toutes les
  5 minutes pendant les mesures suffirait à suivre la dérive, sans
  session dédiée.
- **Calibration NTP en ligne de commande** (`tg-cli calibrate-ntp`,
  faible à moyen). Toute la logique est dans `tg-calib` ; il manque la
  boucle de capture et l'affichage de la progression.
- **Enregistrement en ligne de commande** (`tg-cli record`, faible).
- **Corriger le biais d'amplitude** à 22 050 Hz au-delà de 300° (moyen).
  Il faut d'abord vérifier s'il vient de tg ou du générateur, en
  comparant avec tg compilé sous Linux.
- **Comparaison automatique avec tg compilé** dans la CI Linux (moyen).
  tg se compile sous Ubuntu avec GTK3, PortAudio et FFTW. Il manque un
  mode sans interface pour lui faire analyser un WAV.
- **Détection de l'angle de levée** (élevé). L'estimer à partir des
  durées d'impulsion de plusieurs amplitudes, pour les calibres absents de
  la base.

### Interface

- **Version anglaise** (faible à moyen). Les textes sont regroupés dans
  `ui/textes.rs` ; il faut un mécanisme de choix de langue.
- **Export de la bande papier en image** (faible), pour un forum ou une
  fiche.
- **Thème clair** (faible). egui le fournit ; il reste à l'exposer dans
  les Paramètres.
- **Signal sonore quand la mesure est stable** (faible), pour un
  utilisateur qui règle la raquette sans regarder l'écran.
- **Mode réglage** (moyen) : grandes valeurs lisibles de loin et tendance
  de la marche sur les 30 dernières secondes, pendant qu'on agit sur la
  raquette.
- **Mise en cache des listes** affichées dans la vue Mesure (fichiers
  WAV, montres) au lieu de les relire à chaque image (faible).

### Données

- **Import des fichiers `.tgj`** de tg (moyen).
- **Partage de la base de calibres** : contributions par pull request,
  avec la source obligatoire (faible). Le format TOML le permet déjà.
- **Courbe de marche sur une journée de porter** (moyen) : relier les
  mesures successives d'une montre à l'heure du remontage.

# Bilan

## Objectifs

| Objectif | État |
|---|---|
| Reproduire les fonctions de tg | Fait, sauf le format `.tgj` (remplacé par le WAV et l'historique) |
| Calibration de la carte son par NTP, sans appareil | Fait (bibliothèque `tg-calib` et application) |
| Utilisable par un débutant | Fait : assistant, diagnostic en clair, base de calibres, textes en français |
| Paramètres, dont le choix du micro | Fait (onglet Paramètres) |

## Ce qui a été livré

- **tg-core** : port du traitement du signal de tg (`algo.c`, logique de
  `computer.c`).
  - Fenêtres de 2 à 16 s, filtres, autocorrélation, période, amplitude,
    beat error, détection de la cadence, mode light.
  - Calibration quartz.
  - Lecture et écriture WAV, générateur de montres synthétiques.
  - Horloge monotone commune.
- **tg-audio** : capture du micro par cpal, sous Windows (WASAPI) et Linux
  (ALSA).
  - Horodatage de chaque bloc, détection des pertes et des erreurs du flux.
  - Vumètre et diagnostic du niveau.
- **tg-calib** : client SNTP par salves (plus petit délai) et repli
  contrôlé sur l'horloge système.
  - Régression pondérée, incertitude à 95 %, arrêt à la cible.
  - Garde-fous contre les pertes et les sauts.
  - Stockage par micro et fréquence, calibration quartz.
- **tg-cli** : `analyze` (texte ou JSON), `synth`, `quartz`, `devices`.
- **tg-rust** (application egui) : mesure en direct, avec bande papier et
  formes d'onde.
  - Diagnostic avec voyants.
  - Assistant de première utilisation.
  - Calibrations NTP et quartz.
  - Test en six positions.
  - Fiches de montres (SQLite), exports CSV, PDF et image.
  - Enregistrement et relecture WAV.
  - Paramètres.
- **Base de calibres** : 24 calibres (Seiko, ETA, Sellita, Miyota), chacun
  avec sa source. 16 sont vérifiés sur les fiches des fabricants ; pour les
  8 autres, seule la tolérance de marche reste à vérifier.
- **CI** GitHub Actions sous Windows et Linux : format, clippy, tests,
  doctests, couverture (≥ 80 % exigés).

## Précision obtenue

La précision a été mesurée sur le générateur synthétique et vérifiée par
un sous-agent qui ne l'avait pas écrit.

- **Marche** : dans ±0,5 s/j sur les 18 scénarios de parité. Écart
  ≤ 0,07 s/j sur le balayage 12 000 et 14 400 bph.
- **Beat error** : dans ±0,1 ms partout.
- **Amplitude** : dans ±5°, sauf deux cas extrêmes. Le premier est à
  22 050 Hz, 36 000 bph et 310° (+5,5°) ; le second à 72 000 bph et 290°
  (+5,2°). Le biais augmente avec l'amplitude et quand la fréquence
  d'échantillonnage baisse.
- **Calibration NTP** (simulation d'une carte à +37 ppm avec gigue
  réseau) :
  - +37 ppm retrouvés ;
  - l'intervalle à 95 % contient la vraie valeur dans 100 % des
    160 sessions ;
  - convergence médiane vers 0,3 s/j en 51 minutes environ.

## Écarts avec la demande

Ces écarts sont assumés et doivent être connus.

- **Pas de comparaison avec tg compilé.** GTK3, PortAudio et FFTW n'ont
  pas été installés sous Windows. La parité repose sur la lecture du code
  et le générateur. La comparaison est proposée dans `IDEES.md`, via la CI
  Linux.
- **Deux différences de calcul volontaires avec tg.** D-11 replie la
  forme d'onde sur la période exacte, ce qui rend l'amplitude plus juste.
  D-13 rend mesurables 12 000 et 14 400 bph.
- **Couverture de tg-audio à 80,4 %.** Le reste est le chemin matériel
  de la capture, impossible à exécuter en CI. core, calib et cli dépassent
  98 %.
- **Interface egui sans tests automatiques.** Toute la logique en a été
  sortie et testée (86 à 100 %). L'affichage a été vérifié à la main, avec
  des captures. Le lancement a été vérifié par moi, pas par un sous-agent
  de revue de l'interface comme prévu au plan.
- **`docs/TESTS.md` écrit au dernier jalon**, et non mis à jour à chaque
  jalon : les chiffres des jalons intermédiaires sont dans l'historique
  des commits et dans ce bilan.
- **Calibration NTP non essayée sur une vraie heure de réseau** de bout en
  bout. Le client SNTP a interrogé pool.ntp.org avec succès (test ignoré
  par défaut) et la capture réelle du micro a fonctionné, mais la
  convergence n'a été validée qu'en simulation.
- **Commandes `tg-cli record` et `calibrate-ntp` non faites.** Elles sont
  notées comme peu coûteuses dans `IDEES.md`.
- **Script de démonstration** testé sous Windows PowerShell 5.1 seulement.

## Revues

Chaque bloc important a été relu par un sous-agent qui ne l'avait pas
écrit :

- parité et générateur ;
- simulation NTP ;
- application.

Les défauts confirmés ont été corrigés dans des commits `fix(...)` :

- 12 000 et 14 400 bph ;
- pertes audio de moins de 50 ms ;
- sauts NTP de 40 ms ;
- options de la CLI ;
- dix défauts de l'application (repli NTP, enregistrement au changement
  de source, calibration quartz remise à zéro, fichiers écrasés, etc.).

Les défauts restants, tous mineurs, sont décrits dans les limites du
README et dans `IDEES.md` :

- un gros WAV est chargé en entier ;
- certaines listes sont relues à chaque image ;
- une latence audio qui change durablement interrompt la calibration NTP.

## Pour aller plus loin

Voir `docs/IDEES.md`. Le plus utile serait :

1. la comparaison automatique avec tg compilé dans la CI ;
2. une calibration NTP réelle d'une heure, sur plusieurs cartes son ;
3. la correction de température de la carte son.

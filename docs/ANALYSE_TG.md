# Analyse de tg (version 0.5.2)

Ce document résume le fonctionnement de tg tel qu'il est écrit dans `legacy/src/`.
Il sert de référence pour le portage en Rust. Chaque élément indique son
équivalent prévu en Rust et le crate où il atterrit. Les points que le code ne
rend pas clairs sont signalés par **« Point obscur »**.

Fichiers de tg : `algo.c` (traitement du signal), `audio.c` (capture PortAudio),
`computer.c` (thread de calcul), `interface.c` (fenêtre GTK), `output_panel.c`
(dessins), `config.c` (fichier INI), `serializer.c` (fichiers `.tgj`), `tg.h`
(constantes et structures).

## 1. Capture (audio.c)

- **Périphérique** : uniquement l'entrée par défaut de PortAudio
  (`start_portaudio`, l.112). Aucun choix de micro, ni dans l'interface ni dans
  la configuration.
- **Format** : float32, **44 100 Hz codés en dur** (`PA_SAMPLE_RATE`), 1 ou 2
  canaux. En stéréo, tg stocke la **somme** L+R, pas la moyenne.
- **Tampon circulaire** de `44100 << 5` échantillons, soit 32 s. Un compteur
  global `timestamp` (u64) compte les trames reçues ; il est mis à jour sous
  mutex.
- **Mode « light »** : un échantillon sur deux est gardé, sans filtre
  anti-repliement. La parité est conservée d'un callback à l'autre. Les fenêtres
  d'analyse passent alors à 22 050 Hz.
- Aucun filtrage à la capture. Aucune détection de perte d'échantillons.

**En Rust** : `crates/audio` (cpal, choix du périphérique, mélange des canaux,
tampon circulaire, horodatage monotone de chaque callback, détection des pertes
et des erreurs de flux). La décimation « light » est une fonction pure de
`crates/core` (`core::stream::Decimator`), pour être testée et partagée avec la
relecture WAV.

## 2. Fenêtres d'analyse et cadence

- 4 fenêtres (`NSTEPS`) de `sr·2^(i+1)` échantillons : **2, 4, 8 et 16 s**
  (1, 2, 4 et 8 s en mode light). Toutes sont recalculées de zéro à chaque
  cycle (`analyze_pa_data`, audio.c l.190).
- Cadence : `kick_computer` toutes les **100 ms** (interface.c l.961) ; une fois
  par seconde en calibration.
- Les fenêtres sont traitées de la plus courte à la plus longue, et la boucle
  s'arrête au premier échec. Le nombre de fenêtres réussies (0 à 4) est le
  **niveau de signal** affiché en barres.
- Choix du résultat (`compute_update`, computer.c l.92) : la plus longue fenêtre
  réussie dont `sigma ≤ period/10000`. Si aucune ne convient, le résultat
  précédent reste affiché, marqué « périmé » (jaune).

**En Rust** : `core::analyzer::Analyzer` (fenêtres, choix, niveau de signal).

## 3. Filtrage et autocorrélation (algo.c, `prepare_data`, l.299)

Pour chaque fenêtre de N échantillons :
1. passe-haut biquad Butterworth d'ordre 2 à **3 000 Hz** (`make_hp`) ;
2. suppresseur de bruit (`noise_suppressor`, l.265), sauf en mode light :
   énergie glissante sur 20 ms, médiane des maxima par demi-seconde ; tout
   échantillon dont l'énergie locale dépasse 2× cette médiane est mis à zéro
   (élimine les chocs et bruits forts) ;
3. redressement (valeur absolue), puis passe-bas biquad à 3 000 Hz : on obtient
   une enveloppe ;
4. retrait de la moyenne, fenêtre en cosinus surélevé sur 0,1 s à chaque bout ;
5. **autocorrélation par FFT** sur 2N points (zéros ajoutés), stockée dans
   `samples_sc`.

**En Rust** : `core::filter` (biquads), `core::dsp` (le reste), FFT avec
`realfft`.

## 4. Estimation de la période (algo.c l.335-457)

- `peak_detector(a, b)` : maximum sur [a, b], rejeté s'il est ≤ 0, s'il ne
  redescend pas sous la médiane des deux côtés, ou s'il y a plus de 20 passages
  au-dessus de (max+médiane)/2 (signal trop bruité).
- **BPH automatique** (`estimate_period`) : premier pic de l'autocorrélation
  entre sr/12 et sr, puis recherche de sous-multiples (pic à 90 % au moins), et
  vérification du pic à 1,5× (détection d'un double déclenchement).
- **BPH imposé** : pic cherché à `7200·sr/bph ± sr/50`.
- **Affinage** (`compute_period`) : pics aux multiples successifs de la période
  (tolérance ±0,02·sr) jusqu'aux 2/3 de la fenêtre ; moyenne des estimations
  dont le début dépasse 1/3 de la fenêtre ; `sigma` = écart-type.
- `period` désigne la durée de **deux battements** (tic + tac), en échantillons.
- Une période ≥ sr/2 est rejetée (`process`, l.902). **Conséquence** : 12 000 bph
  (0,6 s) n'est jamais mesurable, et 14 400 bph (0,5 s) seulement si la montre
  avance. Ce comportement est reproduit et documenté (cf. DECISIONS.md, D-07).

**En Rust** : `core::dsp` (`peak_detector`, `estimate_period`, `compute_period`).

## 5. Forme d'onde et détection du tic et du tac (l.543-681)

- `compute_phase` : moyenne des échantillons repliés sur une demi-période, puis
  phase du fondamental (atan2), pour aligner la forme d'onde.
- `compute_waveform` : forme d'onde moyenne sur une période, avec une moyenne
  tronquée (`tmean` : 20 % des valeurs les plus fortes exclues), puis
  soustraction du niveau de bruit (médiane d'un sous-échantillonnage).
- Autocorrélation de la forme d'onde ; le pic proche de P/2 donne l'écart
  tic→tac (`tic_to_toc`) et un premier beat error `P/2 − tic_to_toc`.
- Forme d'onde repliée (tic + tac superposés), lissée par `smooth` (maximum
  glissant à décroissance exponentielle sur 0,5 ms) ; son maximum est la
  position du tic, le tac est à `tic + tic_to_toc`.
- **Continuité tic/tac** : la position est comparée au `last_tic` du cycle
  précédent ; si le décalage est proche de P/2, tic et tac sont échangés, pour
  que le « tic » reste le même battement d'un cycle à l'autre.

**En Rust** : `core::dsp` (`compute_phase`, `compute_waveform`,
`compute_parameters`).

## 6. Amplitude et beat error final (`compute_amplitude`, l.745)

- Lissage sur 1 ms de la forme d'onde.
- Niveau de bruit : maximum entre P/8 et P/4 après chaque battement.
- Seuil initial `max(1 % du maximum global, 1,4 × bruit)`, multiplié par 1,4 à
  chaque essai tant qu'il reste sous 20 % du maximum global.
- Pour le tic et pour le tac : on part de P/8 avant le battement, on cherche le
  premier point au-dessus du seuil, puis on monte jusqu'au maximum local. La
  distance de ce point au battement est l'**impulsion** (`tic_pulse`,
  `toc_pulse`), c'est-à-dire le temps entre le déverrouillage et le choc
  principal.
- **Formule** : `A = LA / (2·sin(π·impulsion/P))`, avec LA l'angle de levée.
  Le résultat est accepté si les deux amplitudes sont entre 135° et 360° et
  diffèrent de moins de 60°.
- Le beat error est alors recalculé entre les deux déverrouillages :
  `be = P/2 − |toc − tic + tic_pulse − toc_pulse|`.

**En Rust** : `core::dsp::compute_amplitude`.

## 7. Résultats affichés (`compute_results`, computer.c l.147)

- Fréquence effective : `sr = sr_nominale·(1 + cal/(10·86400))`, `cal` en
  dixièmes de s/j. **C'est le seul point où la calibration intervient.**
- BPH : celui choisi, ou le préréglage le plus proche de `7200/période`
  (`guess_bph`). Préréglages : 12 000, 14 400, 17 280, 18 000, 19 800, 21 600,
  25 200, 28 800, 36 000, 43 200, 72 000.
- **Marche** : `(7200/(bph·P/sr) − 1)·86400` s/j.
- **Beat error** : `|be|·1000/sr` ms.
- **Amplitude** : `LA × amp`, « indisponible » hors de [135°, 360°].

**En Rust** : `core::results` ; la calibration y est exprimée en **ppm**
(cf. DECISIONS.md, D-03).

## 8. Événements et bande papier (`locate_events`, l.683-743 ; computer.c l.128)

- Les battements individuels sont localisés par corrélation du signal avec la
  forme d'onde du tic (puis du tac), par tranches FFT d'une seconde.
- Les instants absolus (en échantillons) sont ajoutés à un anneau de 10 000
  événements, avec dédoublonnage (`> dernier + P/4`).

**En Rust** : `core::dsp::locate_events`, `core::analyzer` (anneau).

## 9. Affichages (output_panel.c)

- **Bandeau numérique** : icône de montre (verte si signal, rouge sinon), barres
  de niveau de signal (0 à 4), puis marche arrondie à 1 s/j avec signe, beat
  error à 0,1 ms, amplitude à 1° (« --- » si indisponible), BPH. Valeurs en
  jaune si le résultat est périmé.
- **Formes d'onde tic et tac** : fenêtre de −25 ms à +10 ms autour du battement,
  enveloppe symétrique normalisée à ±40 %, grille par ms, **échelle d'amplitude**
  en degrés calculée par `t = P·asin(LA/(2A))/π`, trait bleu à la position du
  déverrouillage (lecture visuelle de l'amplitude).
- **Forme d'onde de la période** complète, avec les fenêtres tic et tac
  surlignées.
- **Bande papier** : chaque battement est un point ; une ligne de pixels par
  battement, largeur de bande = 1/10 de battement (`PAPERSTRIP_ZOOM = 10`).
  Lignes horizontales toutes les 10 s (rouge chaque minute), lignes bleues de
  pente égale à la marche mesurée, boutons « < », « > », « Centrer »,
  « Effacer ». Points jaunes si plus d'événement depuis 5 s.
- **Point obscur** : un signal négatif (résultat périmé) donne 0 barre mais une
  icône verte (`!!signal`). Nous affichons l'icône en orange dans ce cas.

**En Rust** : `crates/app` (egui, egui_plot) ; la géométrie de la bande papier
et de l'échelle d'amplitude est extraite en fonctions pures testées
(`app::logique::bande`, `core::results::amplitude_vers_temps`).

## 10. Contrôles et fichiers

- Combo BPH (« guess » + préréglages, saisie libre bornée à [12 000, 72 000]),
  angle de levée [10°, 90°] (défaut 52°), calibration [−100,0 ; +100,0] s/j par
  pas de 0,1.
- Instantanés (onglets figés), sauvegarde `.tgj` (format texte maison), mode
  light, mode calibration.
- Configuration `tg-timer.ini` (groupe `[tg]` : `bph`, `lift_angle`,
  `calibration`, `light_algorithm`), sauvegardée toutes les 10 s.
- **Point obscur / bug probable** : à l'initialisation sans configuration,
  interface.c l.940 calcule `cal` en s/j au lieu de dixièmes de s/j (facteur 10).
  Sans effet en pratique (la fréquence réelle rapportée par PortAudio est la
  nominale). Non reproduit.

**En Rust** : `crates/app` (paramètres TOML, instantanés). Le format `.tgj`
n'est pas repris ; il est remplacé par l'enregistrement WAV et l'historique
SQLite (cf. DECISIONS.md, D-09).

## 11. Calibration par montre à quartz (algo.c l.814-939, computer.c l.79-126)

- L'utilisateur coche « Calibrate » et pose une montre à quartz (1 tic par
  seconde) sur le micro. Aucune consigne n'est affichée.
- La période est imposée à 1 s (`compute_period(p, 7200)`). Les fenêtres
  courtes servent de test (`test_cal`), la plus longue est traitée
  (`process_cal`).
- À chaque cycle (1 par seconde), la **phase** du front montant du tic dans la
  seconde est mesurée, si le maximum est dans [0,4 ; 0,6] s de la forme d'onde.
  Un point est gardé toutes les 0,9 s au moins, jusqu'à **900 points**
  (≈ 15 min).
- **Régression linéaire** de la phase (dépliée autour de sa moyenne circulaire)
  contre le temps : pente × 86 400 = erreur de la carte son en s/j.
- Succès si l'erreur-type de la pente est < 0,1 s/j ; le résultat est alors
  recopié dans le réglage `cal`. Sinon « fail ».
- Bande papier à 1 s par ligne et 10 ms de large en calibration.

**En Rust** : algorithme dans `core::quartz` (il réutilise les fonctions
internes de `core::dsp`), exposé par `crates/calib::quartz` avec la
sauvegarde commune des calibrations.

## 12. Tableau de correspondance

| tg (C) | Rust | Crate |
|---|---|---|
| `make_hp`, `make_lp`, `run_filter` | `filter::Biquad` | core |
| `quickselect`, `tmean`, `vmax` | `stats` | core |
| `prepare_data`, `noise_suppressor` | `dsp::StepProcessor::prepare_data` | core |
| `peak_detector`, `estimate_period`, `compute_period` | `dsp` | core |
| `compute_phase`, `compute_waveform`, `compute_parameters` | `dsp` | core |
| `compute_amplitude`, `locate_events` | `dsp` | core |
| `analyze_pa_data`, `compute_update`, `compute_events` | `analyzer::Analyzer` | core |
| `compute_results`, `guess_bph` | `results`, `bph` | core |
| `add_sample_cal`, `compute_cal`, `analyze_pa_data_cal` | `quartz` | core (+ calib) |
| `paudio_callback`, `fill_buffers` | `capture`, `ring` | audio |
| (absent) calibration NTP | `ntp`, `session`, `regression` | calib |
| `output_panel.c` | `vues::mesure` | app |
| `interface.c`, `config.c` | `app`, `parametres` | app |
| `serializer.c` | (remplacé, cf. D-09) | — |
| (absent) analyse de WAV en ligne de commande | `tg-cli analyze` | cli |

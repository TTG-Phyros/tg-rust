# Plan du portage

Chaque jalon se termine par : `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `cargo test --doc --workspace`, mesure de couverture
(`cargo llvm-cov`), revue en lecture seule par un sous-agent qui n'a pas écrit
le code, corrections, mise à jour de `docs/TESTS.md`, commit.

## J0 : préparation et analyse

- Clone de tg, rangement dans `legacy/`, workspace Cargo, CI.
- `docs/ANALYSE_TG.md` (lecture répartie entre trois sous-agents : capture et
  pipeline, affichages, configuration et fichiers ; algorithme lu directement).
- **Validation** : documents présents, workspace qui compile.

## J1 : parité avec tg (core + cli)

- `core` : port fidèle de `algo.c` et de la logique de `computer.c`
  (fenêtres, choix du résultat, détection du BPH, événements, résultats,
  calibration quartz), générateur synthétique, lecture et écriture WAV.
- `cli` : `synth` (génère un WAV), `analyze` (analyse un WAV), `quartz`
  (calibration quartz sur WAV).
- **Validation** :
  - tests unitaires de chaque fonction ;
  - tests d'intégration du générateur sur une grille de paramètres
    (BPH 18 000 à 36 000, marche −60 à +60 s/j, beat error 0 à 3 ms,
    amplitude 200° à 320°, bruit) : marche ±0,5 s/j, beat error ±0,1 ms,
    amplitude ±5° ;
  - WAV de non-régression figés dans `crates/core/tests/fixtures/` ;
  - un sous-agent de vérification (qui n'a pas écrit le générateur) relance les
    scénarios et rend un tableau injecté/mesuré (`docs/TESTS.md`) ;
  - comparaison avec tg compilé si possible (sinon par lecture du code).

## J2 : audio et calibration NTP

- `audio` : capture cpal (choix du périphérique, fréquence), tampon circulaire,
  horodatage monotone de chaque bloc, détection des pertes et des erreurs.
- `calib` : client SNTP (salves, plus petit délai), source d'horloge système
  de repli (si l'OS la dit synchronisée), régression linéaire, incertitude,
  détection des sauts, critère d'arrêt, stockage par périphérique + fréquence.
- **Validation** : test déterministe avec carte simulée à +37 ppm et faux
  serveur NTP (décalage + gigue) ; un sous-agent qui n'a pas écrit `calib`
  relance le scénario et rend le ppm mesuré et son incertitude.

## J3 : application et aides débutants

Lots parallélisables une fois `docs/INTERFACES.md` posé :
- A. assistant de première utilisation (vumètre, saturation, signal faible,
  bruit, placement, BPH à confirmer, calibre, proposition de calibration) ;
- B. diagnostic en clair (seuils dans un fichier TOML, stabilité) ;
- C. base de calibres (TOML intégré + surcharge, recherche tolérante) — valeurs
  relevées par un sous-agent de recherche avec sources ;
- D. test multi-positions, fiches de montres, historique SQLite, export CSV/PDF ;
- E. enregistrement et relecture WAV ;
- paramètres (micro, fréquence, serveurs NTP, angle de levée, seuils…).
- **Validation** : logique pure testée (seuils aux limites, recherche, calculs
  multi-positions, géométrie de la bande papier), lancement de l'application
  vérifié par un sous-agent de revue UI.

## J4 : propositions, documentation, démo

- `docs/IDEES.md`, implémentation des idées peu coûteuses.
- `docs/BILAN.md`, `docs/DEMO.md`, `demo/` (WAV, paramètres, script).
- Revue documentation ↔ code par un sous-agent.
- Demande d'approbation, puis seulement fork, push et suivi de la CI.

## Découpe entre sous-agents

| Tâche | Qui |
|---|---|
| Lecture de tg | 3 sous-agents Explore + moi (algo.c) |
| core (DSP), cli | moi (cœur critique pour la parité) |
| audio | sous-agent, contre `docs/INTERFACES.md` |
| calib | sous-agent, contre `docs/INTERFACES.md` |
| base de calibres (données sourcées) | sous-agent de recherche |
| logique pure de l'app (diagnostic, multi-positions, historique, exports) | sous-agent |
| UI egui, fusion | moi |
| vérification parité / NTP | sous-agents qui n'ont pas écrit le code |
| revues de jalon | sous-agent de revue en lecture seule |

# Tests

État au jalon final (20 décembre 2026). Toutes les commandes se lancent
depuis la racine du dépôt.

```
cargo test --workspace            # tests unitaires, d'intégration et doctests
cargo test --workspace --doc      # doctests seuls
cargo llvm-cov -p tg-core -p tg-audio -p tg-calib --summary-only
```

Les tests suivent l'organisation AAA (Arrange, Act, Assert). Les noms sont
en français et décrivent le comportement attendu.

## Bilan chiffré

| Crate | Unitaires | Intégration | Doctests | Ignorés | Couverture (lignes) |
|---|---|---|---|---|---|
| tg-core | 55 | 9 (parité 7, non-régression 2) | 12 | 1 | 98,5 % |
| tg-audio | 36 | — | 6 | 1 | 80,4 % |
| tg-calib | 42 | 6 (simulation NTP) | 9 | 1 | 98,1 % |
| tg-cli | 9 | 4 (de bout en bout) | 2 | — | 99,3 % |
| tg-app | 88 | — | 12 | — | 65,7 % (voir plus bas) |

En tout : 230 tests unitaires, 19 tests d'intégration et 41 doctests, tous
passants. La couverture combinée de core, audio et calib est de 94,9 %
des lignes ; la CI échoue sous 80 %.

Tests ignorés (lancés à la main avec `--ignored`) :

- `tg-core` `generer_fixtures` : régénère les WAV figés ;
- `tg-audio` `capture_une_seconde` : ouvre un vrai micro et bloque le
  callback 300 ms sans perte (vérifié sur ce poste) ;
- `tg-calib` `requete_reelle_pool_ntp` : interroge pool.ntp.org.

### Couverture de tg-audio

Les 20 % non couverts sont le chemin matériel de `Capture::start`
(ouverture du flux cpal et ses callbacks). Il n'est pas exécutable en CI
sans carte son. Toute la logique testable en a été sortie : conversion
des échantillons, horodatage, détection des pertes, vumètre, choix de la
configuration.

### Couverture de tg-app

La logique de l'application est couverte de 86 à 100 % :

- assistant : 100 % ;
- bande papier : 99 % ;
- calibres : 98 % ;
- diagnostic : 98 % ;
- export : 96 % ;
- historique : 99 % ;
- positions : 99 % ;
- paramètres : 97 % ;
- moteur : 87 % ;
- pilote NTP : 88 %.

Le code d'affichage egui (`ui/`) n'a pas de tests automatiques. Il a été
vérifié en lançant l'application, avec des captures d'écran
(`docs/captures/`).

## Ce que vérifie chaque famille de tests

### Traitement du signal (tg-core)

- **Unitaires** : filtres biquad, autocorrélation, recherche de la
  période, calcul de l'amplitude et du beat error, conversions de marche,
  correction de calibration, lecture et écriture des WAV (formats PCM 16,
  24 et 32 bits, flottant, stéréo, fichiers corrompus), générateur.
- **Parité** (`tests/parite.rs`) : grille de cadences (17 280 à
  43 200 bph), de marches, de beat errors, d'amplitudes, d'angles de levée
  et de décalages de carte son injectés par le générateur, à 44,1 kHz. Tolérances : marche ±0,5 s/j, beat error
  ±0,1 ms, amplitude ±5°. S'y ajoutent le mode light, le bruit moyen et
  fort, la saturation et une carte son décalée non corrigée. Les cadences
  de 12 000 et 14 400 bph ont un test unitaire. Un balayage indépendant
  (44,1, 48 et 96 kHz ; −120 à +120 s/j ; jusqu'à 72 000 bph) a été
  fait par le sous-agent vérificateur (D-13).
- **Non-régression** (`tests/non_regression.rs`) : quatre WAV figés et
  versionnés dans `crates/core/tests/fixtures/` (montres à 18 000, 21 600
  et 28 800 bph ; montre à quartz sur une carte décalée de +37 ppm), avec
  les résultats attendus.

### Audio (tg-audio)

Mélange des canaux, conversion des formats entiers, horodatage des blocs,
détection des pertes (sauts du compteur et des instants du flux),
vumètre et diagnostic du niveau (trop faible, saturé, trop bruité), choix
de la configuration du périphérique.

### Calibration (tg-calib)

- **Unitaires** : régression pondérée, paquet SNTP (encodage, décodage,
  réponses invalides, « kiss-o'-death »), meilleure salve, détection de
  l'horloge système synchronisée (sorties `timedatectl` et `w32tm`),
  stockage TOML, calibration quartz, garde-fous de session (sauts, pertes,
  callbacks en retard sans perte).
- **Simulation** (`tests/simulation.rs`) : un faux serveur NTP et une carte
  son simulée à +37 ppm, avec gigue réseau, sur une heure. La calibration
  retrouve 37 ppm dans l'incertitude annoncée. L'intervalle à 95 % est
  vérifié sur plusieurs graines. Une perte d'échantillons ou un saut
  d'horloge rend la session invalide ; un serveur injoignable n'aboutit
  jamais à un résultat.
- **Vérification indépendante** : un sous-agent qui n'avait pas écrit le
  code a mené 160 sessions simulées avec ses propres scénarios. La
  couverture de l'intervalle a été de 100 % ; les défauts qu'il a relevés
  (pertes de moins de 50 ms, sauts de 40 ms) sont corrigés (D-14).

### Application (tg-app)

Moteur sans carte son (relecture de WAV, mode light, reconfiguration,
finalisation de l'enregistrement au changement de source), pilote NTP
avec sources factices (convergence à 37 ppm, repli, abandon sans réponse,
pas de repli après une salve réussie), assistant, bande papier,
diagnostic et seuils, base de calibres et recherche tolérante, séquence
multi-positions, historique SQLite, exports CSV, PDF et image, paramètres
(valeurs hors plage, fichier absent ou invalide).

### Ligne de commande (tg-cli)

Synthèse puis analyse d'un WAV, calibration quartz de bout en bout,
messages d'erreur propres, refus des options hors plage, liste des micros sans panique (même sans carte son).

## Comparaison avec tg compilé

Pas faite : tg demande GTK3, PortAudio et FFTW, qui n'ont pas pu être
installés sous Windows dans le cadre de ce travail. La parité repose sur
la lecture du code C (chaque fonction portée cite son fichier) et sur le
générateur synthétique. Les deux différences de calcul volontaires sont
décrites dans D-11 et D-13.

# Décisions et hypothèses

Chaque entrée donne la décision, sa raison et, si besoin, l'écart avec tg.

## D-01 : dépôt et licence

Le code de tg est rangé tel quel dans `legacy/` (commit `chore` dédié). Le
portage est sous GPL-2.0-only, comme tg (« GNU GPL license version 2 », sans
« or later »). Chaque fichier Rust porte l'en-tête SPDX `GPL-2.0-only`.

## D-02 : fidélité de l'algorithme

Le traitement du signal de `algo.c` est porté ligne à ligne (mêmes constantes,
mêmes seuils, mêmes arrondis), y compris des particularités comme
`mean_less_two_greatest`, qui initialise le second maximum à `FLT_MIN`.
Les seules différences concernent la sûreté : là où le C lirait hors d'un
tableau (indices négatifs ou trop grands), la fonction Rust renvoie un échec au
lieu de lire de la mémoire au hasard.

## D-03 : calibration exprimée en ppm

tg stocke la calibration en dixièmes de s/j (`cal`, entier dans [−1000, 1000]).
Le portage la stocke en **ppm** (f64), unité naturelle de l'erreur d'une carte
son : `sr_effective = sr_nominale·(1 + ppm·10⁻⁶)`. C'est exactement la formule
de tg avec `ppm = cal/0,864`. Conversions : 1 ppm = 0,0864 s/j. La plage
acceptée reste ±100 s/j (±1157 ppm).

## D-04 : fréquence d'échantillonnage libre

tg impose 44 100 Hz. Sous WASAPI en mode partagé, la fréquence imposée est
souvent 48 000 Hz. Le portage accepte la fréquence native du périphérique
(choisie dans les paramètres, 44 100 Hz par défaut si disponible) ; les
fenêtres restent de 2, 4, 8 et 16 s.

## D-05 : choix du micro

tg n'utilise que l'entrée par défaut. Le portage permet de choisir le
périphérique d'entrée et la fréquence dans les paramètres ; le choix est
sauvegardé.

## D-06 : mélange des canaux

Comme tg : en stéréo, l'échantillon mono est la somme des deux premiers canaux.

## D-07 : limite des 12 000 et 14 400 bph

tg rejette toute période (2 battements) ≥ sr/2 échantillons, soit ≥ 0,5 s.
12 000 bph n'est donc jamais mesurable, et 14 400 bph seulement si la montre
avance. Le portage reproduisait d'abord ce comportement ; il est remplacé par D-13.

## D-08 : bug de facteur 10 à l'initialisation de `cal`

interface.c l.940 initialise `cal` en s/j au lieu de dixièmes de s/j. Non
reproduit : sans calibration sauvegardée, la correction vaut 0 ppm.

## D-09 : format `.tgj` non repris

Les instantanés `.tgj` de tg ne sont pas relus. Leur rôle est repris par
l'enregistrement WAV (fonction E, qui permet de tout ré-analyser) et par
l'historique SQLite. Les instantanés de l'interface existent toujours en
mémoire (bouton « Figer »).

## D-10 : cadence d'analyse

Comme tg : une analyse toutes les 100 ms au plus en mesure, une par seconde en
calibration quartz. En ligne de commande, l'analyse d'un WAV rejoue le
fichier par blocs (0,5 s par défaut, réglable avec `--pas`) : la mesure
finale ne dépend pas de la cadence, seule la bande papier en a besoin, et un
pas de 0,5 s divise le temps de calcul par 5.

## D-11 : repliement de la forme d'onde sur la période exacte

`compute_waveform()` de tg replie le signal tous les `ceil(period)`
échantillons, alors que la période réelle n'est presque jamais entière.
Sur une fenêtre de 16 s, l'erreur s'accumule (jusqu'à un échantillon par
période, soit plus d'une milliseconde sur 60 périodes) et étale les
battements : l'amplitude mesurée varie alors de 8° à 10° selon la partie
fractionnaire de la période (constaté sur le générateur : 292° pour 300°
injectés à 28 800 bph et −25 s/j). Le portage replie sur la période exacte
(`round(k + j·period)`), comme `compute_phase()` le fait déjà. La marche
n'est pas affectée ; l'amplitude et le beat error sont plus justes
(écart ≤ 2,5° sur la grille de parité). Avec D-13, c'est l'une des deux différences de calcul
volontaires avec tg.

## D-12 : générateur synthétique

Chaque battement est modélisé par deux clics (sinusoïdes amorties à 6 kHz,
constante de temps 0,25 ms) : le déverrouillage (40 % de l'intensité), puis
le choc principal, après la durée d'impulsion `P·asin(LA/(2A))/π`. C'est la
relation exacte qu'inverse tg ; le générateur vérifie donc la chaîne de
mesure, pas la physique d'un échappement réel. Le bruit est blanc et
gaussien, à graine fixée.

## D-13 : 12 000 et 14 400 bph mesurables

La vérification indépendante a montré qu'avec la limite de tg (D-07), une
montre à 14 400 bph qui retarde n'était jamais mesurée, alors que
l'interface propose ces cadences. La limite passe de 0,5 à 0,65 fois la
fréquence d'échantillonnage (`MAX_PERIOD_FRACTION`). Balayage sur
générateur (44,1, 48 et 96 kHz ; −120, −45, 0, +45, +120 s/j) : 12 000 et
14 400 bph sont mesurés dans tous les cas, avec un écart ≤ 0,07 s/j. Les
fenêtres d'analyse (2 s au minimum) contiennent encore plus de trois
périodes. Limite restante : 12 000 bph en mode économe à +120 s/j n'est
pas mesuré.

## D-14 : garde-fous supplémentaires de la calibration NTP

Trois défauts relevés par la simulation indépendante sont corrigés :

- une perte d'échantillons de moins de 50 ms échappe au détecteur de
  `tg-audio` et faussait la calibration (−19 ppm pour 40 ms perdues). La
  session suit maintenant le retard minimal des callbacks par fenêtres de
  10 s ; une perte décale durablement ce minimum, alors qu'un callback en
  retard ne le touche pas. Une deuxième différence au-delà de 10 ms rend
  la session invalide. Aucune fausse alerte sur 160 sessions simulées ;
  pertes de 40 et 250 ms détectées ;
- le plancher de détection des sauts de l'horloge de référence passe de
  50 à 20 ms (4 sauts de 40 ms détectés sur 6 ; les 2 autres faussent le
  résultat d'environ 0,5 s/j, limite connue) ;
- sans aucune réponse de serveur, la session restait « en cours »
  indéfiniment : l'application l'arrête à la durée maximale.

Limite assumée : un pilote audio qui augmente durablement sa latence
(changement de période WASAPI, périphérique USB ou Bluetooth) décale aussi
ce minimum ; la session échoue alors sans produire de faux résultat.

L'incertitude annoncée est prudente (environ 1,5 fois l'erreur réelle,
couverture de 100 % au lieu de 95 %) : on la garde ainsi plutôt que de la
resserrer sans données réelles.

## D-15 : options de la CLI validées

`--bph`, `--la` et `--cal-ppm` hors plage sont refusés avec un message,
au lieu de produire des mesures absurdes (`--cal-ppm 1e9`).

## D-16 : capture d'écran et options de démarrage de l'application

`tg-rust FICHIER.wav` relit un fichier au démarrage (et un WAV glissé sur
la fenêtre est relu) ; `--vue NOM` ouvre une vue donnée. Cela sert aux
débutants (« Ouvrir avec ») et aux captures de `docs/DEMO.md`, faites par
l'API Windows `PrintWindow` sans dépendance supplémentaire.

## D-17 : repli NTP limité au démarrage

Le repli sur l'horloge système n'est tenté que tant qu'aucune salve NTP
n'a abouti. Ensuite, une coupure réseau passagère est seulement signalée
et la salve est réessayée 30 s plus tard : changer de référence en cours
de route obligerait à repartir de zéro et ferait perdre la mesure déjà
accumulée.

## D-18 : un seul test touche le vrai pilote audio

cpal 0.15 garde, sous Windows, un énumérateur WASAPI global créé dans
l'appartement COM du premier thread qui s'en sert. Quand ce thread se
termine, COM est libéré et l'énumérateur devient invalide : l'utiliser
ensuite depuis un autre thread provoque une violation d'accès (constatée
sur la machine Windows de la CI, sans carte son). libtest donnant un thread
éphémère à chaque test, un seul test de `tg-audio` interroge le pilote.
L'application n'est pas exposée : elle n'appelle cpal que depuis le thread
de l'interface et celui du moteur, qui vivent aussi longtemps qu'elle. Un
futur appel à cpal depuis un thread de courte durée devra en tenir compte.

## D-19 : tampon d'une seconde sous Windows

Avec le tampon par défaut de cpal, un blocage de 300 ms du callback faisait
perdre environ 280 ms de son (mesuré sur un micro USB) et interrompait la
calibration NTP. Sous Windows, la capture demande un tampon d'une seconde :
le même blocage ne perd plus rien, et les blocs arrivent toujours toutes
les 10 ms. Sous Linux et macOS, cpal allongerait les blocs eux-mêmes : le
défaut est gardé.

Le son en attente arrive alors en retard mais complet. Le détecteur de
trous se fie donc à l'horodatage de capture quand il est valable, et à
l'horloge monotone sinon. Une vraie perte interrompt toujours la
calibration ; la session garde en plus son propre contrôle (D-14).

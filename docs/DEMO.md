# Démonstration

La démonstration n'a besoin ni de micro ni de montre. Elle analyse un
enregistrement synthétique dont les valeurs sont connues d'avance.

## En une commande

Lancer depuis la racine du dépôt :

```
powershell -ExecutionPolicy Bypass -File demo/demo.ps1
```

Ajoutez `-Interface` pour ouvrir ensuite l'application sur le fichier.
Sous Linux, `pwsh demo/demo.ps1` devrait fonctionner (non testé).

Le script fait quatre étapes :

1. il compile en release ;
2. il régénère `demo/montre_demo.wav` ;
3. il l'analyse avec `tg-cli` ;
4. il compare le résultat aux valeurs attendues et écrit `obtenu.txt` et
   `obtenu.json`.

Il s'arrête avec un code d'erreur si une valeur sort de sa tolérance.

## Le fichier

`demo/montre_demo.wav` simule une montre de 28 800 bph pendant 30 s, à
44,1 kHz. Les paramètres sont dans `demo/parametres.toml`, et le fichier
est régénéré à l'identique (graine fixe) par :

```
tg-cli synth --out demo/montre_demo.wav --sr 44100 --bph 28800 --rate 6.5 --be 0.4 --amp 275 --la 52 --noise 0.02 --duration 30 --seed 2026
```

## Commande d'analyse

```
tg-cli analyze demo/montre_demo.wav --la 52
```

## Résultats attendus et obtenus

| Grandeur | Injectée | Tolérance | Obtenue | Écart |
|---|---|---|---|---|
| Cadence | 28 800 bph | exacte | 28 800 bph (détectée) | 0 |
| Marche | +6,5 s/j | ±0,5 | +6,485 s/j | 0,015 |
| Beat error | 0,4 ms | ±0,1 | 0,387 ms | 0,013 |
| Amplitude | 275° | ±5 | 277,3° | 2,3 |
| Signal | 4/4 | — | 4/4 | — |

Sortie de `tg-cli` (`demo/obtenu.txt`) :

```
Fichier     : demo/montre_demo.wav (44100 Hz, 30,0 s)
Cadence     : 28800 bph (détectée)
Marche      : +6,5 s/j
Beat error  : 0,39 ms
Amplitude   : 277°
Signal      : 4/4
Stabilité   : ±0,01 s/j (écart-type des 10 dernières mesures)
Battements  : 239
```

L'amplitude est surestimée d'environ 2°. Ce biais connu augmente avec
l'amplitude et quand la fréquence d'échantillonnage baisse (voir les
limites du README).

## L'application

```
target/release/tg-rust demo/montre_demo.wav
```

Les captures ci-dessous ont été faites sous Windows 11, sur ce même
fichier, en thème clair (la première vue est aussi montrée en sombre).

### Mesure

![Vue Mesure](captures/mesure.png)

![Vue Mesure en thème sombre](captures/mesure-sombre.png)

Les quatre grandeurs s'affichent en grand. Les voyants verts et les
phrases du diagnostic n'apparaissent qu'une fois la mesure stable.

La bande papier montre deux traces (le tic et le tac). Elles sont
penchées vers la droite : la montre avance. Leur écart horizontal
correspond au beat error. Les lignes bleues suivent la marche mesurée.

À droite, les formes d'onde du tic et du tac montrent le déverrouillage
(petit pic) puis le choc principal (à 0 ms). Leur écart donne
l'amplitude.

### Calibration

![Vue Calibration](captures/calibration.png)

Deux méthodes de calibration sont proposées :

- la calibration NTP, disponible dès qu'un micro est ouvert ;
- la calibration par montre à quartz, celle de tg.

Les calibrations enregistrées sont listées par micro et par fréquence.

### Paramètres

![Vue Paramètres](captures/parametres.png)

On y règle :

- le choix du micro et de la fréquence ;
- le calibre, choisi dans le catalogue (aussi accessible depuis la vue Mesure) ;
- la cadence et l'angle de levée, modifiable même avec un calibre choisi ;
- le mode économe ;
- une correction manuelle ;
- les serveurs NTP et la durée des calibrations ;
- les durées du test multi-positions.

### Multi-positions et fiches de montres

![Vue Multi-positions](captures/positions.png)

![Page d'une montre](captures/montres.png)

Chaque fiche retient le calibre, la cadence et l'angle de levée de la montre.
« Montre à mesurer », dans la barre latérale, liste toutes les montres
enregistrées avec leur dernière mesure. Un clic sur une montre applique ses
réglages et ouvre sa page. Celle-ci n'affiche que l'étape en cours et avance
d'elle-même avec le signal :

1. poser la montre contre le micro ;
2. ne plus la toucher pendant la stabilisation ;
3. lire le résultat et l'enregistrer.

Le menu **Options** permet de modifier la fiche, d'exporter les mesures (CSV,
PDF) ou de supprimer la montre.

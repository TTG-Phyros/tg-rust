# Fichiers WAV figés (non-régression)

Produits une seule fois par le générateur synthétique (`tg_core::synth`),
puis versionnés. Ne pas les modifier : toute évolution du code doit
retrouver ces valeurs. Pour les régénérer (seulement si le générateur
change volontairement) :

    cargo test -p tg-core --test non_regression -- --ignored

| Fichier | Fréquence | Durée | BPH | Marche | Beat error | Amplitude | Angle de levée | Bruit |
|---|---|---|---|---|---|---|---|---|
| montre_21600_p5.wav | 22 050 Hz | 20 s | 21 600 | +5,0 s/j | 0,5 ms | 280° | 52° | 2 % |
| montre_28800_m12.wav | 22 050 Hz | 20 s | 28 800 | −12,0 s/j | 1,2 ms | 240° | 50° | 2 % |
| montre_18000_p30.wav | 22 050 Hz | 20 s | 18 000 | +30,0 s/j | 0,0 ms | 220° | 42° | 1 % |
| quartz_16k_p37ppm.wav | 16 000 Hz | 60 s | quartz, 1 tic/s | carte à +37 ppm | — | — | — | 1 % |

Tous en PCM 16 bits mono, graine 7 (montres) et 9 (quartz).

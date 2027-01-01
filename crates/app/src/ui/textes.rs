// SPDX-License-Identifier: GPL-2.0-only
//! Textes de l'interface, regroupés ici pour une traduction future.
//!
//! Les messages produits par la logique (diagnostic, assistant, erreurs des
//! crates) restent dans leurs modules ; ceux-ci sont les libellés fixes de
//! l'interface.

use tg_audio::SignalQuality;

pub const TITRE: &str = "tg-rust — timegrapher";

pub const VUE_MESURE: &str = "Mesure";
pub const VUE_POSITIONS: &str = "Multi-positions";
pub const VUE_MONTRES: &str = "Montre à mesurer";
pub const AJOUTER_MONTRE: &str = "Ajouter une montre";
pub const CHOISIR_MONTRE: &str =
    "Choisissez votre montre dans la barre latérale pour garder ce résultat.";
pub const VUE_CALIBRATION: &str = "Calibration";
pub const VUE_PARAMETRES: &str = "Paramètres";
pub const ASSISTANT: &str = "Assistant";

pub const MARCHE: &str = "Marche";
pub const CADENCE: &str = "Cadence";
pub const SIGNAL: &str = "Signal";
pub const UNITE_BE: &str = "ms";
pub const UNITE_BPH: &str = "bph";
pub const PAS_DE_MESURE: &str = "---";
pub const PERIME: &str = "(résultat ancien : le signal a été perdu)";
pub const DEVINE: &str = "détectée";
pub const IMPOSEE: &str = "imposée";

pub const SOURCE_MICRO: &str = "Micro";
pub const SOURCE_FICHIER: &str = "Fichier WAV";
pub const DEMARRER: &str = "▶ Démarrer";
pub const ARRETER: &str = "■ Arrêter";
pub const ENREGISTRER_WAV: &str = "⏺ Enregistrer le son";
pub const ARRETER_ENREGISTREMENT: &str = "■ Arrêter l'enregistrement";
pub const RELIRE: &str = "▶ Relire ce fichier";
pub const CHEMIN_WAV: &str = "Chemin du fichier WAV :";
pub const ENREGISTREMENTS: &str = "Enregistrements :";
pub const VITESSE: &str = "Vitesse de relecture";
pub const FIN_FICHIER: &str = "Fin du fichier.";

pub const BANDE: &str = "Bande papier";
pub const GAUCHE: &str = "◀";
pub const DROITE: &str = "▶";
pub const CENTRER: &str = "Centrer";
pub const EFFACER: &str = "Effacer";
pub const TIC: &str = "Tic";
pub const TAC: &str = "Tac";
pub const LEGENDE_BANDE: &str = "Une ligne par battement, le plus récent en haut. Traces verticales : la montre est à l'heure ; penchées vers la droite en montant : elle avance ; vers la gauche : elle retarde. Les lignes bleues suivent la marche mesurée.";

pub const NON_CALIBRE: &str = "La carte son de ce micro n'est pas calibrée : la marche peut être fausse de quelques secondes par jour.";
pub const CALIBRATION_ANCIENNE: &str = "La calibration de ce micro date de";
pub const CALIBRER: &str = "Calibrer";
pub const CALIBRE_AVEC: &str = "Carte son calibrée";
pub const AUCUN_INCIDENT: &str = "Aucune perte de son";

pub const NTP_TITRE: &str = "Calibration par Internet (NTP) — aucun appareil nécessaire";
pub const NTP_EXPLICATION: &str = "Le nombre d'échantillons reçus de la carte son est comparé, pendant une heure environ, à l'heure exacte donnée par des serveurs de temps. Si le micro n'est pas calibré, ou l'est depuis trop longtemps, la mesure commence en silence dès son ouverture : si vous avez déjà mesuré des montres un moment, elle est en partie faite. La carte son doit rester ouverte et l'ordinateur allumé ; vous pouvez continuer à l'utiliser normalement.";
pub const NTP_TEMPERATURE: &str = "Conseil : le quartz de la carte son dérive avec la température. Calibrez de préférence l'ordinateur déjà chaud (allumé depuis une demi-heure), dans les conditions où vous mesurerez vos montres.";
pub const NTP_LANCER: &str = "Lancer la calibration NTP";
pub const NTP_ARRETER: &str = "Arrêter la calibration";
pub const NTP_SOURCE: &str = "Source de temps :";
pub const NTP_ETAPES: [&str; 3] = [
    "Contacter le serveur de temps (quelques secondes)",
    "Première estimation (après 3 mesures de l'heure)",
    "Affiner jusqu'à la précision visée",
];
pub const NTP_RESTE_INCONNU: &str = "Temps restant connu dès la première réponse du serveur…";
pub const NTP_REUSSIE: &str =
    "Calibration réussie et enregistrée ; elle sera appliquée automatiquement à ce micro.";
pub const NTP_MICRO_REQUIS: &str =
    "Ouvrez d'abord un micro (onglet Mesure) : la calibration porte sur une carte son précise.";

pub const QUARTZ_TITRE: &str = "Calibration avec une montre à quartz (méthode de tg)";
pub const QUARTZ_EXPLICATION: &str = "Posez une montre à quartz contre le micro. Son battement d'une seconde sert de référence ; il faut environ 15 minutes.";
pub const QUARTZ_LANCER: &str = "Démarrer avec une montre à quartz";
pub const QUARTZ_ARRETER: &str = "Revenir à la mesure";
pub const QUARTZ_ENREGISTRER: &str = "Enregistrer cette calibration";
pub const QUARTZ_ECHEC: &str =
    "Échec : le signal du quartz est trop irrégulier. Vérifiez le placement et recommencez.";

pub const CALIBRATIONS_ENREGISTREES: &str = "Calibrations enregistrées";

pub const P_MICRO: &str = "Micro (périphérique d'entrée)";
pub const P_MICRO_DEFAUT: &str = "Micro par défaut du système";
pub const P_ACTUALISER: &str = "Actualiser la liste";
pub const P_FREQUENCE: &str = "Fréquence d'échantillonnage";
pub const P_AUTO: &str = "Automatique";
pub const P_BPH: &str = "Cadence (bph)";
pub const P_BPH_AUTO: &str = "Détection automatique";
pub const P_ANGLE: &str = "Angle de levée";
pub const P_ANGLE_AIDE: &str = "Donné par le fabricant du calibre ; 52° si vous ne le connaissez pas. Glissez ou cliquez pour saisir le vôtre. Il ne sert qu'au calcul de l'amplitude.";
pub const P_LIGHT: &str = "Mode économe (moins de calcul, moins précis)";
pub const P_CALIBRE: &str = "Calibre de la montre";
pub const P_CAL_MANUELLE: &str = "Correction manuelle de la carte son (ppm)";
pub const P_SERVEURS: &str = "Serveurs NTP (un par ligne)";
pub const P_CIBLE: &str = "Incertitude visée (s/j)";
pub const P_INTERVALLE: &str = "Intervalle entre salves NTP (s)";
pub const P_DUREE_MAX: &str = "Durée maximale d'une calibration (s)";
pub const P_AGE_MAX: &str = "Proposer de recalibrer après (jours)";
pub const P_STABILISATION: &str = "Stabilisation par position (s)";
pub const P_MESURE_POSITION: &str = "Mesure par position (s)";
pub const P_ENREGISTRER: &str = "Enregistrer et appliquer";
pub const P_ANNULER: &str = "Annuler les modifications";
pub const P_ENREGISTRES: &str = "Paramètres enregistrés.";
pub const P_RELANCER_ASSISTANT: &str = "Relancer l'assistant de première utilisation";
pub const P_DOSSIER: &str = "Les paramètres sont enregistrés dans :";

pub const A_PRECEDENT: &str = "◀ Précédent";
pub const A_SUIVANT: &str = "Suivant ▶";
pub const A_TERMINER: &str = "Terminer";
pub const A_QUITTER: &str = "Passer l'assistant";
pub const A_BIENVENUE: &str = "Ce logiciel écoute le tic-tac d'une montre mécanique avec un micro et en déduit sa marche (avance ou retard par jour), son beat error (symétrie du tic et du tac) et son amplitude (ampleur d'oscillation du balancier). L'assistant vous guide en quelques étapes.";
pub const A_CONFIRMER: &str = "Oui, c'est la bonne cadence";
pub const A_AUTRE_CADENCE: &str = "Autre cadence :";
pub const A_CADENCE_ATTENTE: &str = "Cadence pas encore détectée…";
pub const A_LANCER_CALIB: &str = "Lancer la calibration à la fin de l'assistant";
pub const A_FIN: &str = "Tout est prêt. Laissez la montre contre le micro : les valeurs se stabilisent en une dizaine de secondes.";

pub const HORS_CATALOGUE: &str = "Autre ou inconnu (angle personnalisé)";
pub const RECHERCHE: &str = "Rechercher (ex. 2824, NH35, 7750)";

/// Qualité du signal en clair.
pub fn qualite(q: Option<SignalQuality>) -> &'static str {
    match q {
        None => "Écoute en cours…",
        Some(SignalQuality::Ok) => "Son correct",
        Some(SignalQuality::TooWeak) => {
            "Son trop faible : rapprochez le micro ou montez le volume d'entrée"
        }
        Some(SignalQuality::Clipping) => "Son saturé : baissez le volume d'entrée",
        Some(SignalQuality::TooNoisy) => "Trop de bruit de fond",
    }
}

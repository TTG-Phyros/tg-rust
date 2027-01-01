// SPDX-License-Identifier: GPL-2.0-only
//! Base de calibres et recherche tolérante.
//!
//! La base intégrée vient de `assets/calibres.toml` (tableau `[[calibre]]`).
//! Un fichier utilisateur de même forme ajoute des calibres ou remplace ceux
//! de même nom (comparaison sur le nom normalisé).
//!
//! La recherche ignore la casse, les espaces, tirets, points et accents, et
//! tolère jusqu'à deux fautes de frappe (distance de Damerau-Levenshtein).
//!
//! ```
//! use tg_app::logique::calibres::BaseCalibres;
//! # fn main() -> Result<(), tg_app::logique::calibres::CalibresError> {
//! let base = BaseCalibres::depuis_toml(r#"
//!     [[calibre]]
//!     nom = "ETA 2824-2"
//!     fabricant = "ETA"
//!     bph = 28800
//!     source = "fiche technique"
//! "#)?;
//! let trouves = base.rechercher("2842", 5);  // transposition
//! assert_eq!(trouves[0].0.bph, 28800);
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};

/// Base intégrée au programme.
const CALIBRES_INTEGRES: &str = include_str!("../../assets/calibres.toml");

/// Erreur de chargement d'une base de calibres.
#[derive(Debug)]
pub enum CalibresError {
    /// Le fichier n'a pas pu être lu.
    Lecture {
        /// Chemin du fichier.
        chemin: PathBuf,
        /// Erreur d'entrée-sortie.
        source: std::io::Error,
    },
    /// Le TOML est mal formé.
    Syntaxe(toml::de::Error),
}

impl fmt::Display for CalibresError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalibresError::Lecture { chemin, source } => {
                write!(f, "lecture de {} impossible : {source}", chemin.display())
            }
            CalibresError::Syntaxe(e) => write!(f, "base de calibres mal formée : {e}"),
        }
    }
}

impl std::error::Error for CalibresError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CalibresError::Lecture { source, .. } => Some(source),
            CalibresError::Syntaxe(e) => Some(e),
        }
    }
}

/// Un calibre (mouvement) de montre mécanique.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Calibre {
    /// Nom usuel, par exemple « ETA 2824-2 ».
    pub nom: String,
    /// Autres noms (références équivalentes, clones).
    pub alias: Vec<String>,
    /// Fabricant.
    pub fabricant: String,
    /// Cadence, en alternances par heure (bph).
    pub bph: u32,
    /// Angle de levée, en degrés, si connu.
    pub angle_levee: Option<f64>,
    /// Tolérance de marche telle qu'écrite par la source (texte libre).
    pub tolerance_marche: Option<String>,
    /// Borne basse de la tolérance de marche, en s/j.
    pub marche_min: Option<f64>,
    /// Borne haute de la tolérance de marche, en s/j.
    pub marche_max: Option<f64>,
    /// Sources (chaîne ou liste dans le TOML).
    #[serde(deserialize_with = "chaine_ou_liste")]
    pub source: Vec<String>,
    /// « sourcé » ou « à vérifier ».
    pub statut: String,
    /// Remarque libre.
    pub remarque: Option<String>,
}

impl Calibre {
    /// Tolérance de marche `(min, max)` en s/j si les deux bornes sont
    /// connues, finies et ordonnées.
    pub fn tolerance(&self) -> Option<(f64, f64)> {
        match (self.marche_min, self.marche_max) {
            (Some(a), Some(b)) if a.is_finite() && b.is_finite() && a <= b => Some((a, b)),
            _ => None,
        }
    }
}

fn chaine_ou_liste<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum UnOuPlusieurs {
        Un(String),
        Plusieurs(Vec<String>),
    }
    Ok(match UnOuPlusieurs::deserialize(d)? {
        UnOuPlusieurs::Un(s) => vec![s],
        UnOuPlusieurs::Plusieurs(v) => v,
    })
}

#[derive(Deserialize)]
struct Fichier {
    #[serde(default)]
    calibre: Vec<Calibre>,
}

/// Base de calibres consultable.
#[derive(Debug, Clone, Default)]
pub struct BaseCalibres {
    calibres: Vec<Calibre>,
}

impl BaseCalibres {
    /// Charge la base intégrée.
    ///
    /// # Erreurs
    /// [`CalibresError::Syntaxe`] si le fichier intégré est mal formé.
    pub fn integree() -> Result<BaseCalibres, CalibresError> {
        Self::depuis_toml(CALIBRES_INTEGRES)
    }

    /// Charge la base intégrée puis le fichier utilisateur `chemin` s'il est
    /// fourni : ses calibres s'ajoutent ou remplacent ceux de même nom.
    ///
    /// # Erreurs
    /// [`CalibresError::Lecture`] ou [`CalibresError::Syntaxe`].
    pub fn avec_surcharge(chemin: Option<&Path>) -> Result<BaseCalibres, CalibresError> {
        let mut base = Self::integree()?;
        if let Some(chemin) = chemin {
            let texte =
                std::fs::read_to_string(chemin).map_err(|source| CalibresError::Lecture {
                    chemin: chemin.to_path_buf(),
                    source,
                })?;
            base.fusionner(Self::depuis_toml(&texte)?);
        }
        Ok(base)
    }

    /// Lit une base depuis un texte TOML (tableau `[[calibre]]`). Les
    /// calibres sans nom sont ignorés.
    ///
    /// # Erreurs
    /// [`CalibresError::Syntaxe`] si le texte est mal formé.
    pub fn depuis_toml(texte: &str) -> Result<BaseCalibres, CalibresError> {
        let f: Fichier = toml::from_str(texte).map_err(CalibresError::Syntaxe)?;
        let mut base = BaseCalibres::default();
        base.fusionner(BaseCalibres {
            calibres: f.calibre,
        });
        Ok(base)
    }

    /// Ajoute les calibres de `autre`, en remplaçant ceux de même nom
    /// normalisé.
    pub fn fusionner(&mut self, autre: BaseCalibres) {
        for c in autre.calibres {
            let cle = normaliser(&c.nom);
            if cle.is_empty() {
                continue;
            }
            match self.calibres.iter_mut().find(|x| normaliser(&x.nom) == cle) {
                Some(existant) => *existant = c,
                None => self.calibres.push(c),
            }
        }
    }

    /// Tous les calibres, dans l'ordre du fichier.
    pub fn calibres(&self) -> &[Calibre] {
        &self.calibres
    }

    /// Catalogue filtré par `requete` (voir [`Self::rechercher`]) ; entier,
    /// dans l'ordre du fichier, si elle est vide.
    pub fn lister(&self, requete: &str) -> Vec<&Calibre> {
        if requete.trim().is_empty() {
            return self.calibres.iter().collect();
        }
        self.rechercher(requete, usize::MAX)
            .into_iter()
            .map(|(c, _)| c)
            .collect()
    }

    /// Calibre désigné sans ambiguïté par `nom` : son nom, sinon un alias ou
    /// fabricant + nom (casse, accents et ponctuation ignorés).
    pub fn trouver(&self, nom: &str) -> Option<&Calibre> {
        let cle = normaliser(nom);
        self.calibres
            .iter()
            .find(|c| normaliser(&c.nom) == cle)
            .or_else(|| self.calibres.iter().find(|c| cles(c).contains(&cle)))
    }

    /// Cherche les calibres correspondant à `requete`, du plus pertinent au
    /// moins pertinent, au plus `max` résultats. Le score (sur 100) vaut 100
    /// pour une égalité exacte (nom, alias ou fabricant + nom), 80 à 90 pour
    /// un préfixe, 60 à 70 pour une sous-chaîne, 50 − 10 × d pour une clé
    /// entière à distance d de la requête et 40 − 10 × d pour une partie de
    /// clé (fautes de frappe : d ≤ 2, ou d ≤ 1 pour une requête de 3 ou 4
    /// caractères ; aucune tolérance en dessous). Une requête vide ne donne
    /// rien.
    pub fn rechercher(&self, requete: &str, max: usize) -> Vec<(&Calibre, u32)> {
        let q = normaliser(requete);
        if q.is_empty() || max == 0 {
            return Vec::new();
        }
        let q: Vec<char> = q.chars().collect();
        let mut res: Vec<(&Calibre, u32)> = self
            .calibres
            .iter()
            .filter_map(|c| {
                cles(c)
                    .iter()
                    .map(|k| score(&q, &k.chars().collect::<Vec<_>>()))
                    .max()
                    .filter(|s| *s > 0)
                    .map(|s| (c, s))
            })
            .collect();
        res.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.nom.cmp(&b.0.nom)));
        res.truncate(max);
        res
    }
}

/// Formes normalisées sous lesquelles un calibre peut être cherché.
fn cles(c: &Calibre) -> Vec<String> {
    let fab = normaliser(&c.fabricant);
    let mut noms: Vec<String> = std::iter::once(&c.nom)
        .chain(&c.alias)
        .map(|n| normaliser(n))
        .filter(|n| !n.is_empty())
        .collect();
    if !fab.is_empty() {
        let avec_fab: Vec<String> = noms
            .iter()
            .filter(|n| !n.starts_with(&fab))
            .map(|n| format!("{fab}{n}"))
            .collect();
        noms.extend(avec_fab);
    }
    noms
}

fn score(q: &[char], k: &[char]) -> u32 {
    if q == k {
        return 100;
    }
    let ratio = (10 * q.len() / k.len().max(1)) as u32;
    if k.starts_with(q) {
        return 80 + ratio;
    }
    if k.windows(q.len()).any(|w| w == q) {
        return 60 + ratio;
    }
    if q.len() < 3 {
        return 0;
    }
    let limite = if q.len() <= 4 { 1 } else { 2 };
    let entiere = distance(q, k, false);
    if entiere <= limite {
        return 50 - 10 * entiere as u32;
    }
    let partielle = distance(q, k, true);
    if partielle <= limite {
        40 - 10 * partielle as u32
    } else {
        0
    }
}

/// Distance de Damerau-Levenshtein restreinte (transpositions adjacentes).
/// Avec `sous_chaine`, `a` peut s'aligner sur n'importe quelle sous-chaîne
/// de `b` (début et fin libres dans `b`).
fn distance(a: &[char], b: &[char], sous_chaine: bool) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, ligne) in d.iter_mut().enumerate() {
        ligne[0] = i;
    }
    for (j, case) in d[0].iter_mut().enumerate() {
        *case = if sous_chaine { 0 } else { j };
    }
    for i in 1..=n {
        for j in 1..=m {
            let cout = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cout);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    if sous_chaine {
        d[n].iter().copied().min().unwrap_or(n)
    } else {
        d[n][m]
    }
}

/// Normalise un nom pour la recherche : minuscules, accents retirés, seuls
/// les caractères alphanumériques sont gardés.
///
/// ```
/// use tg_app::logique::calibres::normaliser;
/// assert_eq!(normaliser("ETA 2824-2"), "eta28242");
/// assert_eq!(normaliser("Unitas 6497.1 Élaboré"), "unitas64971elabore");
/// ```
pub fn normaliser(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let remplacement = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ý' | 'ÿ' => "y",
            'œ' => "oe",
            'æ' => "ae",
            'ß' => "ss",
            c if c.is_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => continue,
        };
        out.push_str(remplacement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_test() -> BaseCalibres {
        BaseCalibres::depuis_toml(
            r#"
            [[calibre]]
            nom = "ETA 2824-2"
            alias = ["2824"]
            fabricant = "ETA"
            bph = 28800
            angle_levee = 50.0
            marche_min = -12.0
            marche_max = 12.0
            source = ["fiche A", "fiche B"]
            statut = "sourcé"

            [[calibre]]
            nom = "NH35"
            alias = ["NH35A", "4R35"]
            fabricant = "Seiko"
            bph = 21600
            source = "fiche C"
            statut = "à vérifier"

            [[calibre]]
            nom = "SW200-1"
            fabricant = "Sellita"
            bph = 28800

            [[calibre]]
            nom = "Unitas 6497"
            fabricant = "ETA"
            bph = 18000
            champ_inconnu = 3

            [[calibre]]
            nom = "Calibre Été"
            fabricant = "Fabrique"
            bph = 21600

            [[calibre]]
            nom = "  - "
            bph = 1
            "#,
        )
        .unwrap()
    }

    fn premier(base: &BaseCalibres, q: &str) -> Option<String> {
        base.rechercher(q, 5).first().map(|(c, _)| c.nom.clone())
    }

    #[test]
    fn integree_se_charge() {
        // Action
        let base = BaseCalibres::integree().unwrap();
        // Assertion
        assert!(!base.calibres().is_empty());
        assert!(base.calibres().iter().all(|c| !c.nom.trim().is_empty()));
    }

    #[test]
    fn lecture_tolerante() {
        // Action
        let base = base_test();
        // Assertion : le calibre sans nom est ignoré, les champs absents ont
        // une valeur par défaut, source accepte chaîne ou liste.
        assert_eq!(base.calibres().len(), 5);
        let eta = &base.calibres()[0];
        assert_eq!(eta.source, vec!["fiche A", "fiche B"]);
        assert_eq!(eta.tolerance(), Some((-12.0, 12.0)));
        assert_eq!(base.calibres()[1].source, vec!["fiche C"]);
        assert!(base.calibres()[2].source.is_empty());
        assert_eq!(base.calibres()[2].tolerance(), None);
        assert_eq!(base.calibres()[2].angle_levee, None);
    }

    #[test]
    fn toml_corrompu() {
        assert!(matches!(
            BaseCalibres::depuis_toml("[[calibre]\nnom="),
            Err(CalibresError::Syntaxe(_))
        ));
        assert!(matches!(
            BaseCalibres::depuis_toml("[[calibre]]\nbph = \"vite\""),
            Err(CalibresError::Syntaxe(_))
        ));
        assert!(BaseCalibres::depuis_toml("").unwrap().calibres().is_empty());
    }

    #[test]
    fn surcharge_fichier() {
        // Préparation
        let dir = std::env::temp_dir().join(format!("tg-calibres-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let chemin = dir.join("calibres.toml");
        std::fs::write(
            &chemin,
            "[[calibre]]\nnom = \"Mon calibre maison\"\nbph = 19800\n",
        )
        .unwrap();
        let n = BaseCalibres::integree().unwrap().calibres().len();
        // Action
        let base = BaseCalibres::avec_surcharge(Some(&chemin)).unwrap();
        let err = BaseCalibres::avec_surcharge(Some(&dir.join("absent.toml"))).unwrap_err();
        // Assertion
        assert_eq!(base.calibres().len(), n + 1);
        assert_eq!(
            premier(&base, "mon calibre maison").as_deref(),
            Some("Mon calibre maison")
        );
        assert!(err.to_string().contains("absent.toml"));
        assert!(std::error::Error::source(&err).is_some());
        assert_eq!(
            BaseCalibres::avec_surcharge(None).unwrap().calibres().len(),
            n
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fusion_remplace_par_nom_normalise() {
        // Préparation
        let mut base = base_test();
        let autre =
            BaseCalibres::depuis_toml("[[calibre]]\nnom = \"eta 2824.2\"\nbph = 1\n").unwrap();
        // Action
        base.fusionner(autre);
        // Assertion
        assert_eq!(base.calibres().len(), 5);
        assert_eq!(base.calibres()[0].bph, 1);
    }

    #[test]
    fn normalisation() {
        assert_eq!(normaliser("ETA 2824-2"), "eta28242");
        assert_eq!(normaliser("Æœß Ñ"), "aeoessn");
        assert_eq!(normaliser(" .-/ "), "");
        assert_eq!(normaliser("セイコー 7S26"), "セイコー7s26");
    }

    #[test]
    fn corpus_de_requetes() {
        // Préparation
        let base = base_test();
        let cas: &[(&str, Option<&str>)] = &[
            ("ETA 2824-2", Some("ETA 2824-2")),   // exact
            ("eta 2824-2", Some("ETA 2824-2")),   // casse
            ("2824", Some("ETA 2824-2")),         // alias exact / sous-chaîne
            ("eta2824", Some("ETA 2824-2")),      // fabricant + nom, préfixe
            ("ETA-2824.2", Some("ETA 2824-2")),   // ponctuation
            ("2842", Some("ETA 2824-2")),         // transposition
            ("eta 2824-3", Some("ETA 2824-2")),   // substitution
            ("seiko nh35", Some("NH35")),         // fabricant + nom
            ("nh53", Some("NH35")),               // transposition
            ("NH-35A", Some("NH35")),             // alias
            ("4r35", Some("NH35")),               // alias
            ("sw2000", Some("SW200-1")),          // faute de frappe
            ("sellita sw200", Some("SW200-1")),   // fabricant + préfixe
            ("6497", Some("Unitas 6497")),        // sous-chaîne
            ("unitsa 6497", Some("Unitas 6497")), // transposition longue
            ("calibre ete", Some("Calibre Été")), // accents
            ("CALIBRE ÉTÉ", Some("Calibre Été")), // Unicode majuscule
            ("", None),
            ("  -- ", None),
            ("zzzzzzzz", None),
            ("x", None),
            ("セイコー", None),
            ("🙂", None),
        ];
        for (q, attendu) in cas {
            // Action
            let r = premier(&base, q);
            // Assertion
            assert_eq!(r.as_deref(), *attendu, "requête {q:?}");
        }
    }

    #[test]
    fn scores_et_limite() {
        // Préparation
        let base = base_test();
        // Action
        let exact = base.rechercher("NH35", 10);
        let prefixe = base.rechercher("NH3", 10);
        let faute = base.rechercher("nh53", 10);
        // Assertion
        assert_eq!(exact[0].1, 100);
        assert!((80..=90).contains(&prefixe[0].1));
        assert_eq!(faute[0].1, 40);
        assert!(base.rechercher("2824", 0).is_empty());
        assert_eq!(base.rechercher("e", 2).len(), 2);
        // Tri décroissant
        let tous = base.rechercher("e", 10);
        assert!(tous.windows(2).all(|w| w[0].1 >= w[1].1));
    }

    #[test]
    fn catalogue_entier_ou_filtre() {
        let base = base_test();
        assert_eq!(base.lister(" ").len(), base.calibres().len());
        assert_eq!(base.lister("nh35")[0].nom, "NH35");
        assert!(base.lister("zzzzzzzz").is_empty());
    }

    #[test]
    fn calibre_designe() {
        let base = base_test();
        let nom = |q| base.trouver(q).map(|c| c.nom.as_str());
        assert_eq!(nom("eta 2824-2"), Some("ETA 2824-2"));
        assert_eq!(nom("2824"), Some("ETA 2824-2"));
        assert_eq!(nom("Seiko NH35"), Some("NH35"));
        assert_eq!((nom("282"), nom("")), (None, None));
    }

    #[test]
    fn distances() {
        let v = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(distance(&v("ab"), &v("ba"), false), 1);
        assert_eq!(distance(&v(""), &v("abc"), false), 3);
        assert_eq!(distance(&v("abc"), &v(""), true), 3);
        assert_eq!(distance(&v("2842"), &v("eta28242"), true), 1);
        assert_eq!(distance(&v("kitten"), &v("sitting"), false), 3);
    }
}

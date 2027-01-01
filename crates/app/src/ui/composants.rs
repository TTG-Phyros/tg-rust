// SPDX-License-Identifier: GPL-2.0-only
//! Thèmes clair et sombre, et composants visuels communs : cartes,
//! sélecteurs segmentés, entrées de navigation, cadran et jauge à zones.

use crate::logique::diagnostic::Voyant;
use crate::parametres::Theme;
use eframe::egui::{self, Color32, Frame, RichText, Shape, Stroke};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Couleurs d'un thème. Textes : contraste ≥ 4,5:1 sur `fond`.
pub(super) struct Palette {
    /// Fond des panneaux et des cartes.
    pub fond: Color32,
    pub lateral: Color32,
    pub bordure: Color32,
    pub texte: Color32,
    pub doux: Color32,
    pub accent: Color32,
    /// Texte posé sur `accent`.
    pub sur_accent: Color32,
    /// Repère d'une jauge sans verdict.
    pub repere: Color32,
    pub segments: Color32,
    pub texte_segment: Color32,
    /// Segment ou entrée de navigation choisis.
    pub actif: Color32,
    pub selection: Color32,
    pub vert: Color32,
    pub orange: Color32,
    pub rouge: Color32,
    /// Zones des jauges : vert, orange, rouge, inconnue.
    pub zones: [Color32; 4],
    /// Bandeau de verdict (fond, encre) : attente, vert, orange, rouge.
    pub bandeaux: [(Color32, Color32); 4],
    /// Bande papier : fond, lignes, minutes, pente.
    pub papier: [Color32; 4],
    pub barre_eteinte: Color32,
}

pub(super) const CLAIR: Palette = Palette {
    fond: Color32::WHITE,
    lateral: rgb(243, 243, 245),
    bordure: rgb(228, 228, 231),
    texte: rgb(29, 29, 31),
    doux: rgb(110, 110, 115),
    accent: rgb(10, 91, 196),
    sur_accent: Color32::WHITE,
    repere: rgb(142, 142, 147),
    segments: rgb(237, 237, 240),
    texte_segment: rgb(72, 72, 74),
    actif: Color32::WHITE,
    selection: rgb(214, 228, 248),
    vert: rgb(30, 142, 62),
    orange: rgb(178, 80, 0),
    rouge: rgb(200, 30, 30),
    zones: [
        rgb(168, 221, 183),
        rgb(246, 214, 160),
        rgb(242, 184, 184),
        rgb(236, 236, 239),
    ],
    bandeaux: [
        (rgb(244, 244, 246), rgb(29, 29, 31)),
        (rgb(238, 247, 240), rgb(20, 92, 41)),
        (rgb(253, 244, 229), rgb(122, 62, 0)),
        (rgb(252, 236, 236), rgb(140, 20, 20)),
    ],
    papier: [
        rgb(250, 250, 251),
        rgb(235, 235, 239),
        rgb(230, 150, 150),
        rgb(156, 192, 240),
    ],
    barre_eteinte: rgb(210, 210, 214),
};

pub(super) const SOMBRE: Palette = Palette {
    fond: rgb(28, 28, 30),
    lateral: rgb(36, 36, 39),
    bordure: rgb(58, 58, 62),
    texte: rgb(242, 242, 247),
    doux: rgb(160, 160, 167),
    accent: rgb(100, 165, 255),
    sur_accent: rgb(10, 22, 44),
    repere: rgb(142, 142, 147),
    segments: rgb(44, 44, 48),
    texte_segment: rgb(205, 205, 212),
    actif: rgb(72, 72, 78),
    selection: rgb(38, 66, 112),
    vert: rgb(80, 210, 120),
    orange: rgb(255, 170, 60),
    rouge: rgb(255, 110, 100),
    zones: [
        rgb(44, 112, 70),
        rgb(128, 94, 38),
        rgb(128, 52, 52),
        rgb(58, 58, 62),
    ],
    bandeaux: [
        (rgb(40, 40, 44), rgb(242, 242, 247)),
        (rgb(24, 52, 34), rgb(140, 225, 165)),
        (rgb(60, 42, 18), rgb(255, 200, 130)),
        (rgb(62, 28, 28), rgb(255, 165, 160)),
    ],
    papier: [
        rgb(36, 36, 40),
        rgb(52, 52, 58),
        rgb(120, 60, 60),
        rgb(70, 110, 170),
    ],
    barre_eteinte: rgb(70, 70, 76),
};

/// Palette du thème affiché.
pub(super) fn pal(ui: &egui::Ui) -> &'static Palette {
    pal_sombre(ui.visuals().dark_mode)
}

/// Palette du thème affiché, hors d'un `Ui`.
pub(super) fn pal_ctx(ctx: &egui::Context) -> &'static Palette {
    pal_sombre(ctx.style().visuals.dark_mode)
}

fn pal_sombre(sombre: bool) -> &'static Palette {
    if sombre {
        &SOMBRE
    } else {
        &CLAIR
    }
}

impl Palette {
    /// Couleur franche d'un voyant (texte, repère).
    pub fn voyant(&self, v: Voyant) -> Color32 {
        match v {
            Voyant::Vert => self.vert,
            Voyant::Orange => self.orange,
            Voyant::Rouge => self.rouge,
        }
    }

    /// Teinte douce d'une zone de jauge.
    fn zone(&self, v: Option<Voyant>) -> Color32 {
        self.zones[v.map_or(3, |v| v as usize)]
    }
}

fn visuels(p: &Palette, mut v: egui::Visuals) -> egui::Visuals {
    v.panel_fill = p.fond;
    v.window_fill = p.fond;
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.window_corner_radius = 14.into();
    v.menu_corner_radius = 10.into();
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = 8.into();
    }
    v.widgets.inactive.weak_bg_fill = p.segments;
    v
}

/// Prépare les styles clair et sombre ; le choix suit `theme`.
pub(super) fn appliquer_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_visuals_of(egui::Theme::Light, visuels(&CLAIR, egui::Visuals::light()));
    ctx.set_visuals_of(egui::Theme::Dark, visuels(&SOMBRE, egui::Visuals::dark()));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        for (style, taille) in [
            (egui::TextStyle::Body, 14.0),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Heading, 22.0),
        ] {
            if let Some(f) = s.text_styles.get_mut(&style) {
                f.size = taille;
            }
        }
    });
    choisir_theme(ctx, theme);
}

/// Bascule entre clair, sombre et thème du système.
pub(super) fn choisir_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::Clair => egui::ThemePreference::Light,
        Theme::Sombre => egui::ThemePreference::Dark,
        Theme::Systeme => egui::ThemePreference::System,
    });
}

/// Carte bordée, arrondie, sur toute la largeur disponible.
pub(super) fn carte<R>(ui: &mut egui::Ui, contenu: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .stroke(Stroke::new(1.0_f32, pal(ui).bordure))
        .corner_radius(14)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // contenu toujours empilé, quelle que soit la mise en page autour
            ui.vertical(contenu).inner
        })
        .inner
}

/// Valeurs côte à côte : libellé au-dessus, valeur en grand.
pub(super) fn valeurs<const N: usize>(ui: &mut egui::Ui, v: [(&str, String); N]) {
    ui.columns(N, |c| {
        for (ui, (libelle, valeur)) in c.iter_mut().zip(v) {
            ui.label(doux(ui, libelle));
            ui.label(
                RichText::new(valeur)
                    .size(22.0)
                    .strong()
                    .color(pal(ui).texte),
            );
        }
    });
}

/// Libellé secondaire (gris).
pub(super) fn doux(ui: &egui::Ui, t: impl Into<String>) -> RichText {
    RichText::new(t).color(pal(ui).doux)
}

/// Entrée de la barre latérale ; renvoie vrai si elle est cliquée.
pub(super) fn entree_nav(ui: &mut egui::Ui, actif: bool, texte: &str) -> bool {
    let p = pal(ui);
    let t = RichText::new(texte).size(14.0);
    let t = if actif {
        t.color(p.accent).strong()
    } else {
        t.color(p.texte_segment)
    };
    let b = egui::Button::new(t)
        .fill(if actif { p.actif } else { Color32::TRANSPARENT })
        .stroke(Stroke::NONE)
        .corner_radius(8)
        .truncate()
        .min_size(egui::vec2(ui.available_width(), 36.0));
    ui.add(b).clicked()
}

/// Bouton principal (fond de la couleur d'accent).
pub(super) fn bouton_principal<'a>(ui: &egui::Ui, texte: &'a str) -> egui::Button<'a> {
    let p = pal(ui);
    egui::Button::new(RichText::new(texte).color(p.sur_accent).strong())
        .fill(p.accent)
        .corner_radius(10)
        .min_size(egui::vec2(0.0, 34.0))
}

/// Sélecteur segmenté ; renvoie vrai si la valeur a changé.
pub(super) fn segmente<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    valeur: &mut T,
    options: &[(T, &str)],
) -> bool {
    let p = pal(ui);
    let mut change = false;
    Frame::new()
        .fill(p.segments)
        .corner_radius(9)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for &(v, t) in options {
                    let actif = *valeur == v;
                    let b = egui::Button::new(RichText::new(t).color(if actif {
                        p.texte
                    } else {
                        p.texte_segment
                    }))
                    .fill(if actif { p.actif } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(7)
                    .min_size(egui::vec2(0.0, 26.0));
                    if ui.add(b).clicked() && !actif {
                        *valeur = v;
                        change = true;
                    }
                }
            });
        });
    change
}

/// Découpe `[min, max]` en `n` pas et regroupe les pas consécutifs de même
/// zone : `(début, fin)` en fraction de 0 à 1, avec la zone.
fn zones(
    (min, max): (f64, f64),
    n: usize,
    zone: &dyn Fn(f64) -> Option<Voyant>,
) -> Vec<(f32, f32, Option<Voyant>)> {
    let mut out: Vec<(f32, f32, Option<Voyant>)> = Vec::new();
    for i in 0..n {
        let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let z = zone(min + (max - min) * f64::from((t0 + t1) / 2.0));
        match out.last_mut() {
            Some(d) if d.2 == z => d.1 = t1,
            _ => out.push((t0, t1, z)),
        }
    }
    out
}

/// Position de `valeur` dans `[min, max]`, de 0 à 1.
fn fraction(valeur: f64, (min, max): (f64, f64)) -> f32 {
    ((valeur - min) / (max - min)).clamp(0.0, 1.0) as f32
}

/// Cadran en arc de 270° : zones colorées et repère à `valeur`. Renvoie le
/// rectangle occupé ; le texte du centre est à dessiner par l'appelant.
pub(super) fn cadran(
    ui: &mut egui::Ui,
    valeur: Option<f64>,
    plage: (f64, f64),
    zone: &dyn Fn(f64) -> Option<Voyant>,
    repere: Color32,
) -> egui::Rect {
    let pa = pal(ui);
    let (rep, p) = ui.allocate_painter(egui::vec2(240.0, 216.0), egui::Sense::hover());
    let c = rep.rect.center_top() + egui::vec2(0.0, 116.0);
    let r = 100.0;
    let point = |t: f32| {
        let a = (135.0 + 270.0 * t).to_radians();
        c + r * egui::vec2(a.cos(), a.sin())
    };
    for (t0, t1, z) in zones(plage, 108, zone) {
        let pas = ((t1 - t0) * 108.0).ceil() as usize;
        let pts = (0..=pas)
            .map(|i| point(t0 + (t1 - t0) * i as f32 / pas as f32))
            .collect();
        p.add(Shape::line(pts, Stroke::new(14.0_f32, pa.zone(z))));
    }
    if let Some(v) = valeur.filter(|v| v.is_finite()) {
        let m = point(fraction(v, plage));
        p.circle(m, 10.0, repere, Stroke::new(3.0_f32, pa.fond));
    }
    let police = egui::FontId::proportional(12.0);
    for (t, x) in [(0.0, plage.0), (1.0, plage.1)] {
        p.text(
            point(t) + egui::vec2(0.0, 18.0),
            egui::Align2::CENTER_CENTER,
            format!("{x:+.0}").replace('-', "−"),
            police.clone(),
            pa.doux,
        );
    }
    rep.rect
}

/// Jauge horizontale à zones, avec un repère à `valeur`.
pub(super) fn barre(
    ui: &mut egui::Ui,
    valeur: Option<f64>,
    plage: (f64, f64),
    zone: &dyn Fn(f64) -> Option<Voyant>,
    repere: Color32,
) {
    let pa = pal(ui);
    let (rep, p) =
        ui.allocate_painter(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let r = rep.rect.shrink2(egui::vec2(8.0, 5.0));
    for (t0, t1, z) in zones(plage, 100, zone) {
        let x = |t: f32| r.left() + t * r.width();
        p.rect_filled(
            egui::Rect::from_x_y_ranges(x(t0)..=x(t1), r.y_range()),
            0.0,
            pa.zone(z),
        );
    }
    if let Some(v) = valeur.filter(|v| v.is_finite()) {
        let m = egui::pos2(r.left() + fraction(v, plage) * r.width(), r.center().y);
        p.circle(m, 7.0, repere, Stroke::new(3.0_f32, pa.fond));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_regroupees() {
        let z = zones((-30.0, 30.0), 60, &|x| {
            Some(if x.abs() <= 10.0 {
                Voyant::Vert
            } else {
                Voyant::Orange
            })
        });
        assert_eq!(z.len(), 3);
        assert_eq!(z[1].2, Some(Voyant::Vert));
        assert!((z[1].0 - 20.0 / 60.0).abs() < 1e-6 && (z[1].1 - 40.0 / 60.0).abs() < 1e-6);
        assert_eq!(fraction(100.0, (0.0, 10.0)), 1.0);
    }
}

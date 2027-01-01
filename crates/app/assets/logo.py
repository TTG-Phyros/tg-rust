# SPDX-License-Identifier: GPL-2.0-only
"""Génère le logo de tg-rust : assets/logo.png (icône de fenêtre et barre
latérale) et assets/logo.ico (icône de l'exécutable Windows). Un cadran
traversé par un battement, sur un carré arrondi bleu.
Il faut Pillow : python assets/logo.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

GRAND = 1024  # dessin suréchantillonné, réduit ensuite (anticrénelage)
TAILLE = 256
BLEU = (10, 91, 196, 255)
BLANC = (255, 255, 255, 255)

img = Image.new("RGBA", (GRAND, GRAND), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle((0, 0, GRAND - 1, GRAND - 1), radius=230, fill=BLEU)
c, r, e = GRAND // 2, 330, 56
d.ellipse((c - r, c - r, c + r, c + r), outline=BLANC, width=e)
# couronne de remontoir, pour qu'on reconnaisse une montre
d.rounded_rectangle((c - 56, 112, c + 56, 192), radius=16, fill=BLANC)
battement = [(250, 540), (395, 540), (450, 400), (525, 690), (590, 450), (630, 540), (774, 540)]
d.line(battement, fill=BLANC, width=50, joint="curve")
for x, y in (battement[0], battement[-1]):
    d.ellipse((x - 25, y - 25, x + 25, y + 25), fill=BLANC)

sortie = Path(__file__).with_name("logo.png")
img.resize((TAILLE, TAILLE), Image.LANCZOS).save(sortie, optimize=True)
img.save(sortie.with_suffix(".ico"), sizes=[(t, t) for t in (16, 24, 32, 48, 64, 256)])
print(sortie)

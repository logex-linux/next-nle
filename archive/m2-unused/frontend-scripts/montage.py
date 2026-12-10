import os, glob
from PIL import Image, ImageDraw

ROOT = 'packages/shot-library/.tmp/qc-evidence'
OUT = '/tmp/nle-m2-captures'
ORIENT = {'16x9': (0.32, 270), '9x16': (0.30, 300), '1x1': (0.31, 230)}
shots = sorted(d for d in os.listdir(ROOT) if os.path.isdir(os.path.join(ROOT, d)) and d != 'continuity')

for orient, (scale, cell_h) in ORIENT.items():
    for locale in ('zh', 'en'):
        cells = []
        for shot in shots:
            p = os.path.join(ROOT, shot, orient, f'{locale}-freeze.png')
            if os.path.exists(p):
                cells.append((shot, Image.open(p).convert('RGB')))
        if not cells:
            continue
        w = int(cells[0][1].width * scale)
        h = int(cells[0][1].height * scale)
        cols = 3
        rows = (len(cells) + cols - 1) // cols
        pad, label_h = 8, 16
        sheet = Image.new('RGB', (cols * (w + pad) + pad, rows * (h + label_h + pad) + pad), (10, 11, 14))
        draw = ImageDraw.Draw(sheet)
        for i, (shot, img) in enumerate(cells):
            x = pad + (i % cols) * (w + pad)
            y = pad + (i // cols) * (h + label_h + pad)
            sheet.paste(img.resize((w, h), Image.LANCZOS), (x, y + label_h))
            draw.text((x + 2, y + 2), shot, fill=(190, 200, 215))
        out = f'{OUT}/m2-library-{orient}-{locale}.png'
        sheet.save(out)
        print(out, len(cells), 'shots')

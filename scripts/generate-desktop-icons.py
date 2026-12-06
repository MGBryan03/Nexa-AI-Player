"""Generate local application branding. Pillow is needed only to regenerate icons."""
from pathlib import Path
from PIL import Image, ImageDraw
root = Path(__file__).resolve().parent.parent
out = root / 'src-tauri' / 'icons'
out.mkdir(parents=True, exist_ok=True)
image = Image.new('RGBA', (512,512), (10,16,21,255))
d = ImageDraw.Draw(image)
d.rounded_rectangle((20,20,492,492),radius=80,outline=(0,210,205,255),width=8)
d.line([(135,375),(135,143),(195,105),(375,360),(375,135)],fill=(0,210,205,255),width=24,joint='curve')
d.line([(135,143),(375,360)],fill=(0,210,205,255),width=14)
d.line([(135,375),(195,405),(195,245)],fill=(0,210,205,255),width=18,joint='curve')
for name,size in [('32x32.png',32),('128x128.png',128),('128x128@2x.png',256)]:
    image.resize((size,size),Image.Resampling.LANCZOS).save(out/name)
image.save(out/'icon.ico',sizes=[(16,16),(32,32),(48,48),(64,64),(128,128),(256,256)])

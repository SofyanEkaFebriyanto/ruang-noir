import pathlib, re, sys

HTML = pathlib.Path("app/ui/index.html").read_text()

def lum(hexc):
    hexc = hexc.lstrip("#")
    rgb = [int(hexc[i:i+2], 16) / 255 for i in (0, 2, 4)]
    lin = [c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4 for c in rgb]
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]

def cr(a, b):
    l1, l2 = sorted([lum(a), lum(b)], reverse=True)
    return (l1 + 0.05) / (l2 + 0.05)

m = re.search(r":root\{(.*?)\}", HTML, re.S)
assert m, "blok :root tidak ditemukan"
TOK = {k.strip(): v.strip().rstrip(";") for k, v in
       re.findall(r"(--[\w-]+)\s*:\s*([^;]+);", m.group(1))}

# (teks, latar, minimum): teks normal AA 4.5, batas interaktif non-teks 3.0
PAIRS = [
    ("--text", "--panel", 4.5), ("--text", "--bg", 4.5), ("--text", "--panel2", 4.5),
    ("--muted", "--panel", 4.5), ("--muted", "--bg", 4.5), ("--muted", "--panel2", 4.5),
    ("--muted-strong", "--panel", 4.5),
    ("--accent", "--panel", 4.5), ("--accent", "--bg", 4.5),
    ("--danger", "--panel", 4.5),
    ("--line-strong", "--panel", 3.0),
]
for name in ["--rakit", "--gaet", "--kulik", "--sebar", "--rancang"]:
    PAIRS.append((name, "--panel", 4.5))
    PAIRS.append((name, "--bg", 4.5))

fails = []
for fg, bg, need in PAIRS:
    if TOK.get(fg) is None or TOK.get(bg) is None:
        fails.append(f"token hilang: {fg} / {bg}"); continue
    r = cr(TOK[fg], TOK[bg])
    print(f"{fg} {TOK[fg]} di {bg} {TOK[bg]}: {r:.2f} (min {need})")
    if r < need: fails.append(f"kontras {fg} di {bg} = {r:.2f} < {need}")
r = cr("#ffffff", TOK["--accent-fill"]); print(f"#ffffff di --accent-fill: {r:.2f} (min 4.5)")
if r < 4.5: fails.append(f"teks putih di accent-fill = {r:.2f} < 4.5")
for old in ["#0a0a0b", "#121214", "#17171a", "#26262b", "#1e1e22"]:
    if old in HTML: fails.append(f"hex gelap lama masih ada: {old}")
print(f"total pasangan diukur: {len(PAIRS) + 1}")
if fails:
    print("FAIL:"); [print(" -", f) for f in fails]; sys.exit(1)
print("KONTRAST GATE PASS")
